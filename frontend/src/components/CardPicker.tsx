import { RESOURCES, type Cards, type Resource } from '../types/game';
import { countCards, RESOURCE_LABELS } from '../utils/labels';
import { RESOURCE_COLORS } from '../utils/hexLayout';
import { ResourceIcon } from './Art';

interface CardPickerProps {
    /** Starts the accessible button names, such as "Discard one wood more". */
    label: string;
    cards: Cards;
    /** The most of each resource; without it only `maxTotal` applies. */
    limits?: Cards;
    maxTotal?: number;
    /** Resources that cannot be picked at all. */
    blocked?: Cards;
    onChange: (cards: Cards) => void;
}

/** Five cards in a row: a click on a card takes one more of it, the button below puts one back. */
export const CardPicker = ({ label, cards, limits, maxTotal, blocked, onChange }: CardPickerProps) => {
    const total = countCards(cards);
    const change = (resource: Resource, delta: number) => {
        onChange({ ...cards, [resource]: (cards[resource] ?? 0) + delta });
    };

    return (
        <div className="picker">
            {RESOURCES.map((resource) => {
                const amount = cards[resource] ?? 0;
                const limit = limits ? limits[resource] ?? 0 : Infinity;
                return (
                    <div key={resource} className={amount > 0 ? 'pick chosen' : 'pick'}>
                        <button
                            className="pick-card"
                            aria-label={`${label} one ${resource} more`}
                            disabled={(blocked?.[resource] ?? 0) > 0 || amount >= limit || (maxTotal !== undefined && total >= maxTotal)}
                            onClick={() => change(resource, 1)}
                        >
                            <span className="card-art" style={{ background: RESOURCE_COLORS[resource] }}>
                                <ResourceIcon resource={resource} size={30} />
                            </span>
                            <strong>{amount}{limits && <small>/{limit}</small>}</strong>
                            <span>{RESOURCE_LABELS[resource]}</span>
                        </button>
                        <button
                            className="pick-less"
                            aria-label={`${label} one ${resource} less`}
                            disabled={amount === 0}
                            onClick={() => change(resource, -1)}
                        >−</button>
                    </div>
                );
            })}
        </div>
    );
};

interface ResourceChoiceProps {
    /** Starts the accessible button names, such as "Give wood". */
    label: string;
    value: Resource | null;
    onChange: (resource: Resource) => void;
    /** A line under each card, such as its rate at the bank. */
    note?: (resource: Resource) => string;
    disabled?: (resource: Resource) => boolean;
}

/** Five cards in a row, one of them chosen. */
export const ResourceChoice = ({ label, value, onChange, note, disabled }: ResourceChoiceProps) => (
    <div className="picker">
        {RESOURCES.map((resource) => (
            <button
                key={resource}
                className="pick-card"
                aria-label={`${label} ${resource}`}
                aria-pressed={value === resource}
                disabled={disabled?.(resource)}
                onClick={() => onChange(resource)}
            >
                <span className="card-art" style={{ background: RESOURCE_COLORS[resource] }}>
                    <ResourceIcon resource={resource} size={30} />
                </span>
                {note && <strong>{note(resource)}</strong>}
                <span>{RESOURCE_LABELS[resource]}</span>
            </button>
        ))}
    </div>
);
