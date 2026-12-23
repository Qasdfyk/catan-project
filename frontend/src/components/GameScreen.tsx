import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { RoomConnection } from '../net/useRoom';
import type { GameView, LegalMoves, Player, Position, PrivateState, PublicState } from '../types/game';
import { ActionBar, type BuildMode } from './ActionBar';
import { Board, type BoardTargets } from './Board';
import { ChatPanel } from './ChatPanel';
import { Dice } from './Dice';
import { CardChoice, DevCards, type ChoiceCard } from './DevCards';
import { GameLog } from './GameLog';
import { CardsIcon, DevCardIcon, KnightIcon, RoadIcon } from './Icons';
import { LogText } from './LogText';
import { DiscardPopup, OfferPopup, OwnOfferPopup, StealPopup, TradePopup, type TradeWith } from './Popups';
import { ResourceCards } from './ResourceCards';
import { CardGainBadge, RollGains } from './RollGains';
import { RollStats } from './RollStats';
import { SideTabs } from './SideTabs';
import { TurnTimer } from './TurnTimer';
import { botLabel } from '../utils/bots';
import { PLAYER_COLORS, PLAYER_TEXT_COLORS } from '../utils/labels';
import { settingsSummary } from '../utils/settings';
import { turnPrompt } from '../utils/turnPrompt';
import { useAnnouncement } from '../utils/useAnnouncement';
import { useChanges } from '../utils/useChanges';
import './game.css';

const NO_TARGETS: BoardTargets = { settlements: [], roads: [], cities: [], robberHexes: [] };

const EMPTY_LEGAL: LegalMoves = {
    settlements: [],
    roads: [],
    cities: [],
    robber_hexes: [],
    steal_targets: [],
    must_discard: 0,
    can_buy_dev_card: false,
    playable_dev_cards: [],
};

interface GameScreenProps {
    state: PublicState;
    mine: PrivateState;
    room: RoomConnection;
    /** Opens the analyzer with the finished game. */
    onReview: () => void;
    /** The dialog at the end of the game; `close` lets the player look at the board. */
    gameOver: (winner: Player, close: () => void) => ReactNode;
    /** Shows the dialog again after it was closed, because it has something new to say. */
    gameOverAgain?: boolean;
    /** Something next to the title: a way out of the game, on a page that needs one. */
    menu?: ReactNode;
    /** Offers are declined for this player; without it the choice is not shown. */
    autoDecline?: { on: boolean; set: (on: boolean) => void };
}

/**
 * The game itself. It knows nothing of where the game runs: a room on the server
 * (pages/RoomPage) and a table inside a static page (the site of
 * catan-analysis-engine) hand it the same views and the same `send`.
 */
export const GameScreen = ({ state, mine, room, onReview, gameOver, gameOverAgain = false, menu, autoDecline }: GameScreenProps) => {
    const game = state.game as GameView;
    const players = state.players as Player[];
    const { send } = room;

    const [buildMode, setBuildMode] = useState<BuildMode>(null);
    /** A choice the player opened: a trade, or the resources of a development card. */
    const [choice, setChoice] = useState<'trade' | ChoiceCard | null>(null);
    const [tradeSide, setTradeSide] = useState<TradeWith>('players');
    const [winnerClosed, setWinnerClosed] = useState(false);
    const changes = useChanges(state, mine.resources);
    const news = useAnnouncement(game.log, players[mine.seat]);
    // Chat messages that arrived while the chat tab was closed
    const [shownTab, setShownTab] = useState('log');
    const [chatSeen, setChatSeen] = useState(0);
    const unreadChat = shownTab === 'chat' ? 0 : Math.max(0, room.chat.length - chatSeen);
    const openTab = (id: string) => {
        if (id === 'chat' || shownTab === 'chat') setChatSeen(room.chat.length);
        setShownTab(id);
    };

    const legal = mine.legal ?? EMPTY_LEGAL;
    const isMyTurn = game.current_seat === mine.seat && !game.is_game_over;
    const inMain = game.turn_phase === 'main_phase';
    const winner = game.winner_seat === null ? null : players[game.winner_seat];
    const prompt = turnPrompt(game, players, mine.seat, legal.must_discard);

    const targets = useMemo<BoardTargets>(() => {
        if (!isMyTurn) return NO_TARGETS;
        switch (game.turn_phase) {
            case 'setup':
                return { ...NO_TARGETS, settlements: legal.settlements, roads: legal.roads };
            case 'road_building':
                return { ...NO_TARGETS, roads: legal.roads };
            case 'move_robber':
                return { ...NO_TARGETS, robberHexes: legal.robber_hexes };
            case 'main_phase':
                return {
                    ...NO_TARGETS,
                    settlements: buildMode === 'settlement' ? legal.settlements : [],
                    roads: buildMode === 'road' ? legal.roads : [],
                    cities: buildMode === 'city' ? legal.cities : [],
                };
            default:
                return NO_TARGETS;
        }
    }, [isMyTurn, game.turn_phase, legal, buildMode]);

    const build = (action: string, position: Position) => {
        send(action, { hex: position.hex, direction: position.direction });
        setBuildMode(null);
    };

    const toggleMode = (mode: BuildMode) => {
        setChoice(null);
        setBuildMode(buildMode === mode ? null : mode);
    };
    const open = (next: 'trade' | ChoiceCard | null) => {
        setBuildMode(null);
        setChoice(next);
    };

    const canRoll = isMyTurn && game.turn_phase === 'roll_dice';
    const canEndTurn = isMyTurn && inMain;
    const endTurn = useCallback(() => {
        setBuildMode(null);
        setChoice(null);
        send('end_turn');
    }, [send]);

    const placing = canEndTurn ? buildMode : null;
    const onBoard = isMyTurn && ['setup', 'move_robber', 'road_building'].includes(game.turn_phase);
    const hint = placing ? `Pick a spot for the ${placing}.` : onBoard ? prompt.text : null;

    // On a phone the page may be scrolled down to the players when the next click belongs on the board
    const boardArea = useRef<HTMLDivElement>(null);
    const needsBoard = hint !== null;
    useEffect(() => {
        const board = boardArea.current;
        if (needsBoard && board && board.getBoundingClientRect().top < 0) board.scrollIntoView();
    }, [needsBoard]);

    // One at a time: what the game waits for comes before what the player opened
    const offer = game.trade_offer;
    const popup = (() => {
        if (legal.must_discard > 0) {
            return (
                <DiscardPopup
                    required={legal.must_discard}
                    limit={state.settings.discard_limit}
                    resources={mine.resources}
                    send={send}
                />
            );
        }
        if (legal.steal_targets.length > 0) {
            return <StealPopup targets={legal.steal_targets} players={players} send={send} />;
        }
        if (offer && offer.proposer_seat === mine.seat) {
            return <OwnOfferPopup offer={offer} players={players} mine={mine} send={send} />;
        }
        if (offer) {
            return (
                <OfferPopup
                    offer={offer}
                    players={players}
                    mine={mine}
                    send={send}
                    onDeclineAll={autoDecline && (() => autoDecline.set(true))}
                />
            );
        }
        if (choice === 'trade') {
            return canEndTurn && (
                <TradePopup
                    mine={mine}
                    bank={game.bank}
                    side={tradeSide}
                    onSide={setTradeSide}
                    send={send}
                    onClose={() => setChoice(null)}
                />
            );
        }
        if (choice && legal.playable_dev_cards.includes(choice)) {
            return <CardChoice key={choice} card={choice} send={send} onClose={() => setChoice(null)} />;
        }
        return null;
    })();

    useEffect(() => {
        document.title = isMyTurn ? 'Your turn · Catan' : 'Catan';
        return () => { document.title = 'Catan'; };
    }, [isMyTurn]);

    useEffect(() => {
        const handleKey = (event: KeyboardEvent) => {
            const target = event.target as HTMLElement;
            if (['INPUT', 'SELECT', 'TEXTAREA'].includes(target.tagName)) return;

            if (event.key === 'Escape') {
                setBuildMode(null);
                setChoice(null);
            }
            if (event.key === 'r' && canRoll) send('roll_dice');
            if (event.key === 'e' && canEndTurn) endTurn();
        };
        window.addEventListener('keydown', handleKey);
        return () => window.removeEventListener('keydown', handleKey);
    }, [canRoll, canEndTurn, endTurn, send]);

    return (
        <div className={isMyTurn ? 'game my-turn' : 'game'}>
            {winner && (!winnerClosed || gameOverAgain) && gameOver(winner, () => setWinnerClosed(true))}

            <header className="topbar">
                <strong>Catan</strong>
                {menu}
                <div className={prompt.act ? 'turn-status act' : 'turn-status'}>
                    {prompt.player && (
                        <span className="turn-player" style={{ color: PLAYER_TEXT_COLORS[prompt.player.color] }}>
                            <span className="swatch" style={{ background: PLAYER_COLORS[prompt.player.color] }} />
                            {prompt.label}
                        </span>
                    )}
                    <span className="status-text" data-testid="instruction">{prompt.text}</span>
                    {state.turn_deadline !== null && (
                        <TurnTimer
                            key={`${state.turn_deadline}:${state.server_time}`}
                            deadline={state.turn_deadline}
                            serverTime={state.server_time}
                        />
                    )}
                </div>
                {(mine.hidden_points ?? 0) > 0 && (
                    <span className="muted" title="Your hidden Victory Point cards">
                        +{mine.hidden_points} hidden VP
                    </span>
                )}
                {game.dice_roll !== null && game.dice.length === 2 && (
                    <Dice key={changes.rollCount} values={game.dice} total={game.dice_roll} rolling={changes.roll !== null} />
                )}
                {game.is_game_over && <button className="topbar-review" onClick={onReview}>Review this game ↗</button>}
                {!room.connected && <span className="offline">Reconnecting…</span>}
            </header>

            {room.error && <div className="toast" role="alert">{room.error}</div>}

            <div className="board-area" ref={boardArea}>
                <Board
                    game={game}
                    players={players}
                    targets={targets}
                    onSettlement={(position) => build('build_settlement', position)}
                    onRoad={(position) => build('build_road', position)}
                    onCity={(position) => build('upgrade_city', position)}
                    onRobber={(hex) => send('move_robber', { hex })}
                    producing={changes.roll?.producing ?? []}
                    recent={changes.built}
                />
                <div className="board-notices">
                    {news && !game.is_game_over && (
                        <p className="board-news" role="status"><LogText entry={news} players={players} /></p>
                    )}
                </div>
            </div>

            <aside className="side">
                <section className="panel" aria-label="Players">
                    <h2>Players</h2>
                    <p className="muted rules" title="Rules of this game">{settingsSummary(state.settings)}</p>
                    {players.map((player) => (
                        <div
                            key={player.seat}
                            className={player.seat === game.current_seat ? 'player active' : 'player'}
                        >
                            <span className="swatch" style={{ background: PLAYER_COLORS[player.color] }} />
                            <span className="player-main">
                                <span className="player-name">
                                    {!player.is_bot && room.sendChat && (
                                        <span className={room.online.includes(player.seat) ? 'dot online' : 'dot'} title="Connection" />
                                    )}
                                    {player.name}
                                    {player.seat === mine.seat && player.name !== 'You' && <span className="muted"> (you)</span>}
                                    {player.is_bot && <span className="muted"> ({botLabel(player.bot_level)})</span>}
                                    <CardGainBadge key={changes.rollCount} gain={changes.roll?.cardGains[player.seat]} />
                                    {!player.is_bot && !room.online.includes(player.seat) && !game.is_game_over && (
                                        <button
                                            className="link"
                                            aria-label={`Let a bot play for ${player.name}`}
                                            onClick={() => send('replace_with_bot', { seat: player.seat })}
                                        >Let a bot play</button>
                                    )}
                                </span>
                                <span className="player-stats">
                                    <span title="Resource cards"><CardsIcon size={16} />{player.card_count}</span>
                                    <span title="Development cards"><DevCardIcon size={16} />{player.dev_card_count}</span>
                                    <span title="Road length" className={game.longest_road_holder === player.color ? 'award' : undefined}>
                                        <RoadIcon size={16} />{player.road_length}
                                        {game.longest_road_holder === player.color && ' ★'}
                                    </span>
                                    <span title="Knights played" className={game.largest_army_holder === player.color ? 'award' : undefined}>
                                        <KnightIcon size={16} />{player.knights_played}
                                        {game.largest_army_holder === player.color && ' ★'}
                                    </span>
                                </span>
                            </span>
                            <strong className="points" title="Victory points" data-testid={`points-${player.seat}`}>
                                {player.victory_points} VP
                            </strong>
                        </div>
                    ))}
                </section>

                {autoDecline && (
                    <label className="panel switch">
                        <span>
                            Decline trade offers for me
                            <small>{autoDecline.on ? 'The bots trade among themselves.' : 'Every offer asks you.'}</small>
                        </span>
                        <input
                            type="checkbox"
                            role="switch"
                            checked={autoDecline.on}
                            onChange={(event) => autoDecline.set(event.target.checked)}
                        />
                    </label>
                )}

                <SideTabs
                    onOpen={openTab}
                    tabs={[
                        { id: 'log', label: 'Log', content: <GameLog log={game.log} players={players} /> },
                        // Nobody to talk to at a table of bots
                        ...(room.sendChat ? [{
                            id: 'chat',
                            label: 'Chat',
                            badge: unreadChat,
                            content: <ChatPanel messages={room.chat} players={players} onSend={room.sendChat} />,
                        }] : []),
                        {
                            id: 'rolls',
                            label: 'Dice',
                            content: <RollStats counts={game.roll_counts} last={game.dice_roll} inTab />,
                        },
                    ]}
                />
            </aside>

            <footer className="handbar">
                <div className="popups">
                    {!game.is_game_over && (popup || (hint && (
                        <p className="board-hint">
                            {hint}
                            {placing && <button className="link" onClick={() => setBuildMode(null)}>Cancel</button>}
                        </p>
                    )))}
                </div>
                {changes.roll && <RollGains key={changes.rollCount} gains={changes.roll.ownGains} />}
                <div className="hand-row">
                    <ResourceCards resources={mine.resources} />
                    <DevCards
                        cards={mine.dev_cards ?? []}
                        playable={legal.playable_dev_cards}
                        send={send}
                        onChoose={open}
                    />
                </div>
                <ActionBar
                    active={canEndTurn}
                    legal={legal}
                    hand={mine.resources}
                    deckCount={game.dev_deck_count}
                    color={PLAYER_COLORS[players[mine.seat].color]}
                    buildMode={placing}
                    trading={choice === 'trade'}
                    canTrade={!offer}
                    onBuild={toggleMode}
                    onBuyCard={() => { open(null); send('buy_dev_card'); }}
                    onTrade={() => open(choice === 'trade' ? null : 'trade')}
                />
                <div className="turn-button">
                    {canRoll ? (
                        <button className="primary big" title="Shortcut: R" onClick={() => send('roll_dice')}>Roll dice</button>
                    ) : canEndTurn ? (
                        <button className="primary big" title="Shortcut: E" onClick={endTurn}>End turn</button>
                    ) : !game.is_game_over && (
                        <p className="turn-wait">{isMyTurn ? 'Your turn' : <>Waiting for <b>{players[game.current_seat].name}</b></>}</p>
                    )}
                </div>
            </footer>
        </div>
    );
};
