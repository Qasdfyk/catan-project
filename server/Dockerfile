# The game server (catan-server). Built on Alpine against musl, so the binary
# needs no libc from the image it runs in.
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
# Line tables help profiling on a laptop; the image does not need them
ENV CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_STRIP=symbols
RUN cargo build --release --locked -p catan-server

FROM alpine:3.22
RUN adduser -D catan && mkdir -p /data/records /data/records-human && chown -R catan /data
USER catan
WORKDIR /home/catan
COPY --from=build /src/target/release/catan-server /usr/local/bin/
# 127.0.0.1 is the default outside a container; here the other services reach it by name
ENV HOST=0.0.0.0 PORT=8000
EXPOSE 8000
CMD ["catan-server"]
