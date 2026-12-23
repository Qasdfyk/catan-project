import { RESOURCES, type Cards } from '../types/game';
import { RESOURCE_COLORS } from '../utils/hexLayout';
import { ResourceIcon } from './Art';

const describe = (cards: Cards) =>
    RESOURCES.filter((resource) => cards[resource]).map((resource) => `${cards[resource]} ${resource}`).join(', ');

/** Resource cards of an offer, one small card per resource with its number. */
export const MiniCards = ({ cards }: { cards: Cards }) => (
    <span className="mini-cards" role="img" aria-label={describe(cards)}>
        {RESOURCES.filter((resource) => cards[resource]).map((resource) => (
            <span key={resource} className="mini-card" style={{ background: RESOURCE_COLORS[resource] }}>
                <ResourceIcon resource={resource} size={30} />
                <b>{cards[resource]}</b>
            </span>
        ))}
    </span>
);
