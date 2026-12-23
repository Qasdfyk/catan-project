import type { Player } from '../types/game';
import { LOG_ICONS, logKind } from '../utils/gameLog';
import { LogText } from './LogText';

interface GameLogProps {
    log: string[];
    players: Player[];
}

/** The game's events, newest first, with an icon for each kind and the players in their colours. */
export const GameLog = ({ log, players }: GameLogProps) => (
    <section className="panel log" aria-label="Game log">
        <h2>Log</h2>
        <ol>
            {[...log].reverse().map((entry, index) => {
                const kind = logKind(entry);
                const icon = LOG_ICONS[kind];
                return (
                    <li key={log.length - index} className={`log-${kind}`}>
                        <span className="log-icon" title={icon.label} aria-hidden="true">{icon.glyph}</span>
                        <LogText entry={entry} players={players} />
                    </li>
                );
            })}
        </ol>
    </section>
);
