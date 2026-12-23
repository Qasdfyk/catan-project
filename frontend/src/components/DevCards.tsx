import { useState, type ReactNode } from 'react';
import type { DevCard, Resource } from '../types/game';
import type { SendAction } from '../net/useRoom';
import { DEV_CARD_HELP, DEV_CARD_LABELS } from '../utils/labels';
import { ResourceChoice } from './CardPicker';
import { KnightIcon, MonopolyIcon, PlentyIcon, RoadIcon, StarIcon } from './Icons';
import { Popup } from './Popup';

export type ChoiceCard = 'monopoly' | 'year_of_plenty';

const ICONS: Record<DevCard, ReactNode> = {
    knight: <KnightIcon />,
    victory_point: <StarIcon />,
    road_building: <RoadIcon />,
    year_of_plenty: <PlentyIcon />,
    monopoly: <MonopolyIcon />,
};

const SHORT: Record<DevCard, string> = {
    knight: 'Knight',
    victory_point: '1 point',
    road_building: '2 roads',
    year_of_plenty: 'Plenty',
    monopoly: 'Monopoly',
};

interface DevCardsProps {
    cards: DevCard[];
    playable: DevCard[];
    send: SendAction;
    /** The card needs a resource picked first (CardChoice). */
    onChoose: (card: ChoiceCard) => void;
}

/** The development cards in the hand, next to the resources; one that can be played is a button. */
export const DevCards = ({ cards, playable, send, onChoose }: DevCardsProps) => {
    const counts = new Map<DevCard, number>();
    cards.forEach((card) => counts.set(card, (counts.get(card) ?? 0) + 1));
    if (counts.size === 0) return null;

    const play = (card: DevCard) => {
        if (card === 'monopoly' || card === 'year_of_plenty') onChoose(card);
        else send(card === 'knight' ? 'play_knight' : 'play_road_building');
    };

    return (
        <div className="dev-cards" role="region" aria-label="Development cards">
            {[...counts].map(([card, count]) => {
                const face = (
                    <>
                        <span className="card-art dev-art">{ICONS[card]}</span>
                        <strong>{count}</strong>
                        <span>{SHORT[card]}</span>
                    </>
                );
                const title = `${DEV_CARD_LABELS[card]}: ${DEV_CARD_HELP[card]}`;
                return playable.includes(card) ? (
                    <button
                        key={card}
                        className="card-pile playable"
                        aria-label={`Play ${DEV_CARD_LABELS[card]}`}
                        title={title}
                        onClick={() => play(card)}
                    >{face}<em className="play-tag">Play</em></button>
                ) : (
                    <div key={card} className="card-pile" title={title}>{face}</div>
                );
            })}
        </div>
    );
};

interface CardChoiceProps {
    card: ChoiceCard;
    send: SendAction;
    onClose: () => void;
}

/** Which resource a Monopoly takes, or which two a Year of Plenty brings. */
export const CardChoice = ({ card, send, onClose }: CardChoiceProps) => {
    const [first, setFirst] = useState<Resource | null>(null);
    const [second, setSecond] = useState<Resource | null>(null);
    const plenty = card === 'year_of_plenty';

    const confirm = () => {
        if (plenty) send('play_year_of_plenty', { first, second });
        else send('play_monopoly', { resource: first });
        onClose();
    };

    return (
        <Popup
            label={DEV_CARD_LABELS[card]}
            title={DEV_CARD_LABELS[card]}
            note={DEV_CARD_HELP[card]}
            onClose={onClose}
        >
            <ResourceChoice label="Take" value={first} onChange={setFirst} />
            {plenty && <ResourceChoice label="And take" value={second} onChange={setSecond} />}
            <div className="popup-buttons">
                <button className="primary" disabled={first === null || (plenty && second === null)} onClick={confirm}>
                    Confirm
                </button>
            </div>
        </Popup>
    );
};
