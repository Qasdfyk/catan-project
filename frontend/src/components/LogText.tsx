import type { Player } from '../types/game';
import { addressed, splitNames } from '../utils/gameLog';
import { PLAYER_TEXT_COLORS } from '../utils/labels';

/** One entry of the game log with the players' names in their colours. */
export const LogText = ({ entry, players }: { entry: string; players: Player[] }) => (
    <span>
        {splitNames(addressed(entry), players).map((part, index) => part.player ? (
            <strong
                key={index}
                className="log-player"
                style={{ color: PLAYER_TEXT_COLORS[part.player.color] }}
            >{part.text}</strong>
        ) : part.text)}
    </span>
);
