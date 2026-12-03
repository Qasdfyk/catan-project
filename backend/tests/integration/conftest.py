"""
The integration tests describe what the game server does through its HTTP API
and Redis, so they run against either implementation:

    pytest tests/integration                        # the FastAPI app, in this process
    CATAN_SERVER=rust pytest tests/integration      # server/ in Rust, as a child process

Tests reach the server only through `client`, Redis (app.state.redis) and the
`server` fixture, which can fix the clock, the first player and the dice, and
break the disk. The Python server does that by swapping functions; the Rust
one reads the same choices from Redis keys (server/app/src/hooks.rs).
"""
import contextlib
import os
import socket
import subprocess
import time
from pathlib import Path
from unittest.mock import patch

import httpx
import pytest
import pytest_asyncio
import redis

from app.core.config import settings
from app.main import app
from app.services.record_store import RecordStore
from app.services.redis_service import RedisService
from app.services.room_service import RoomService

SERVER = os.environ.get("CATAN_SERVER", "python")
RUST_BINARY = Path(__file__).resolve().parents[3] / "server" / "target" / "release" / "catan-server"
HOOK_KEYS = ("test:hooks:clock", "test:hooks:first_seat", "test:hooks:first_seat:asked", "test:hooks:dice",
             "test:hooks:broken_disk", "test:hooks:saves:records", "test:hooks:saves:human")


def pytest_collection_modifyitems(config, items):
    """Against Rust, only tests that talk to a server make sense; the rest test Python code."""
    if SERVER != "rust":
        return
    here = Path(__file__).parent
    skip = pytest.mark.skip(reason="tests Python code, not the server")
    for item in items:
        if Path(item.path).parent == here and "client" not in item.fixturenames:
            item.add_marker(skip)


def _disk_full(*_):
    raise OSError("disk full")


class PythonServer:
    """The FastAPI app in this process; the hooks replace its functions."""

    def __init__(self, tmp_path: Path):
        self.records_dir = tmp_path / "records"
        self.human_records_dir = tmp_path / "records-human"
        # httpx does not run the lifespan, so the app state is set up here
        app.state.redis = RedisService()
        self.rooms = RoomService(app.state.redis, RecordStore(self.records_dir), RecordStore(self.human_records_dir))
        app.state.rooms = self.rooms
        self.stores = {"records": self.rooms.records, "human": self.rooms.human_records}
        self.save_counts = {name: 0 for name in self.stores}
        self.real_saves = {name: store.save for name, store in self.stores.items()}
        self.broken = set()
        for name, store in self.stores.items():
            store.save = self._counted_save(name)
        self.asked = []
        self.fix_first_seat(0)

    def _counted_save(self, name):
        def save(*args):
            self.save_counts[name] += 1
            if name in self.broken:
                _disk_full()
            return self.real_saves[name](*args)
        return save

    def http(self) -> httpx.AsyncClient:
        return httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://test")

    def fix_first_seat(self, seat: int):
        def draw(seats):
            self.asked.append(seats)
            return seat
        self.rooms.first_seat = draw

    def first_seats_asked(self):
        return list(self.asked)

    def set_clock(self, now: float):
        self.rooms.clock = lambda: now

    def break_disk(self, store: str):
        self.broken.add(store)

    def fix_disk(self, store: str):
        self.broken.discard(store)

    def saves(self, store: str) -> int:
        return self.save_counts[store]

    @contextlib.contextmanager
    def next_dice(self, faces):
        with patch("random.randint", side_effect=list(faces)):
            yield

    def close(self):
        pass


class RustServer:
    """server/target/release/catan-server, started for one test with its own record directories."""

    def __init__(self, tmp_path: Path):
        if not RUST_BINARY.exists():
            pytest.fail(f"{RUST_BINARY} is missing: cargo build --release -p catan-server in server/")
        self.records_dir = tmp_path / "records"
        self.human_records_dir = tmp_path / "records-human"
        self.hooks = redis.Redis.from_url(settings.REDIS_URL, decode_responses=True)
        self.hooks.delete(*HOOK_KEYS)
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            self.port = probe.getsockname()[1]
        env = {
            **os.environ,
            "PORT": str(self.port),
            "REDIS_URL": settings.REDIS_URL,
            "INTERNAL_API_KEY": settings.INTERNAL_API_KEY,
            "RECORDS_DIR": str(self.records_dir),
            "HUMAN_RECORDS_DIR": str(self.human_records_dir),
            "CATAN_TEST_HOOKS": "1",
            "RUST_LOG": os.environ.get("RUST_LOG", "error"),
        }
        self.process = subprocess.Popen([RUST_BINARY], env=env)
        self._wait_until_up()
        app.state.redis = RedisService()
        self.fix_first_seat(0)

    def _wait_until_up(self):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                pytest.fail(f"catan-server exited with {self.process.returncode}")
            try:
                if httpx.get(f"http://127.0.0.1:{self.port}/health", timeout=1).status_code == 200:
                    return
            except httpx.TransportError:
                time.sleep(0.02)
        pytest.fail("catan-server did not start in 10 s")

    def http(self) -> httpx.AsyncClient:
        return httpx.AsyncClient(base_url=f"http://127.0.0.1:{self.port}", timeout=30)

    def fix_first_seat(self, seat: int):
        self.hooks.set("test:hooks:first_seat", seat)

    def first_seats_asked(self):
        return [int(n) for n in self.hooks.lrange("test:hooks:first_seat:asked", 0, -1)]

    def set_clock(self, now: float):
        self.hooks.set("test:hooks:clock", repr(float(now)))

    def break_disk(self, store: str):
        self.hooks.sadd("test:hooks:broken_disk", store)

    def fix_disk(self, store: str):
        self.hooks.srem("test:hooks:broken_disk", store)

    def saves(self, store: str) -> int:
        return int(self.hooks.get(f"test:hooks:saves:{store}") or 0)

    @contextlib.contextmanager
    def next_dice(self, faces):
        self.hooks.rpush("test:hooks:dice", *faces)
        try:
            yield
        finally:
            self.hooks.delete("test:hooks:dice")

    def close(self):
        self.process.terminate()
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.hooks.delete(*HOOK_KEYS)
        self.hooks.close()


@pytest.fixture
def server(tmp_path):
    running = RustServer(tmp_path) if SERVER == "rust" else PythonServer(tmp_path)
    yield running
    running.close()


@pytest_asyncio.fixture
async def client(server):
    async with server.http() as http:
        yield http
    await app.state.redis.close()
