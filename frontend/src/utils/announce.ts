import type { Player } from '../types/game';
import { logKind, type LogKind } from './gameLog';

/** The entries added since `before`; the log keeps only its last lines, so the two are matched where they overlap. */
export const newEntries = (before: string[], after: string[]): string[] => {
    for (let kept = Math.min(before.length, after.length); kept > 0; kept -= 1) {
        const from = before.length - kept;
        if (after.slice(0, kept).every((entry, index) => entry === before[from + index])) return after.slice(kept);
    }
    return after;
};

const LOUD: LogKind[] = ['longest_road', 'largest_army', 'bank'];

/** What a player must not miss while looking at the board: being robbed, a Monopoly, an award changing hands. */
export const announcement = (entries: string[], me: Player): string | null => {
    const loud = entries.filter((entry) =>
        entry.endsWith(` stole a card from ${me.name}.`)
        || (entry.includes(' played Monopoly on ') && !entry.startsWith(`${me.name} `))
        || LOUD.includes(logKind(entry)));
    return loud.at(-1) ?? null;
};
