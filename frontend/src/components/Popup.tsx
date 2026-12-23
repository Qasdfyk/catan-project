import type { ReactNode } from 'react';

interface PopupProps {
    /** Names the region for screen readers and the browser checks. */
    label: string;
    title: ReactNode;
    /** Shown under the title. */
    note?: ReactNode;
    /** The game waits for the player's answer: the popup calls for attention. */
    urgent?: boolean;
    onClose?: () => void;
    children: ReactNode;
}

/** A card over the lower edge of the board: what the game asks of the player, or a choice they opened. */
export const Popup = ({ label, title, note, urgent = false, onClose, children }: PopupProps) => (
    <section className={urgent ? 'popup urgent' : 'popup'} aria-label={label}>
        <header>
            <h2>{title}</h2>
            {onClose && <button className="popup-close" aria-label="Close" onClick={onClose}>×</button>}
        </header>
        {note && <p className="muted">{note}</p>}
        {children}
    </section>
);
