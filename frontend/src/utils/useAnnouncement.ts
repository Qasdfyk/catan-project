import { useEffect, useState } from 'react';
import type { Player } from '../types/game';
import { announcement, newEntries } from './announce';

const VISIBLE_MS = 4500;

/** The latest log entry worth showing over the board, for a few seconds. */
export const useAnnouncement = (log: string[], me: Player): string | null => {
    const [seen, setSeen] = useState(log);
    const [shown, setShown] = useState<{ text: string } | null>(null);

    // Derived while rendering, like useChanges: the news shows in the same frame as the move
    if (seen !== log) {
        setSeen(log);
        const text = announcement(newEntries(seen, log), me);
        if (text !== null) setShown({ text });
    }

    useEffect(() => {
        if (shown === null) return;
        const timer = window.setTimeout(() => setShown(null), VISIBLE_MS);
        return () => window.clearTimeout(timer);
    }, [shown]);

    return shown?.text ?? null;
};
