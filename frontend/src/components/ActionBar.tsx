import type { ReactNode } from 'react';
import { RESOURCES, type Cards, type LegalMoves } from '../types/game';
import { CityIcon, DevCardIcon, RoadIcon, SettlementIcon, TradeIcon } from './Icons';
import { ResourceIcon } from './Art';

export type BuildMode = 'settlement' | 'road' | 'city' | null;

const ROAD_COST: Cards = { wood: 1, brick: 1 };
const SETTLEMENT_COST: Cards = { wood: 1, brick: 1, sheep: 1, wheat: 1 };
const CITY_COST: Cards = { wheat: 2, ore: 3 };
const DEV_CARD_COST: Cards = { sheep: 1, wheat: 1, ore: 1 };

/** The price in small resource pictures; those the hand cannot pay for yet are faded. */
const Cost = ({ cost, hand }: { cost: Cards; hand: Cards }) => (
    <span className="cost" aria-hidden="true">
        {RESOURCES.flatMap((resource) => Array.from({ length: cost[resource] ?? 0 }, (_, index) => (
            <span key={`${resource}-${index}`} className={(hand[resource] ?? 0) > index ? undefined : 'missing'}>
                <ResourceIcon resource={resource} size={17} />
            </span>
        )))}
    </span>
);

interface ActionProps {
    name: string;
    /** The accessible name, when the short one under the picture is not enough. */
    label?: string;
    title: string;
    icon: ReactNode;
    footer: ReactNode;
    pressed?: boolean;
    disabled: boolean;
    onClick: () => void;
}

const Action = ({ name, label, title, icon, footer, pressed, disabled, onClick }: ActionProps) => (
    <button className="action" aria-label={label ?? name} aria-pressed={pressed} title={title} disabled={disabled} onClick={onClick}>
        {icon}
        <span className="action-name">{name}</span>
        {footer}
    </button>
);

interface ActionBarProps {
    /** It is this player's turn to build and trade; the bar stays in place either way. */
    active: boolean;
    legal: LegalMoves;
    hand: Cards;
    deckCount: number;
    color: string;
    buildMode: BuildMode;
    trading: boolean;
    canTrade: boolean;
    onBuild: (mode: BuildMode) => void;
    onBuyCard: () => void;
    onTrade: () => void;
}

/** Everything a turn can be spent on, always in the same place at the bottom of the screen. */
export const ActionBar = ({
    active, legal, hand, deckCount, color, buildMode, trading, canTrade, onBuild, onBuyCard, onTrade,
}: ActionBarProps) => (
    <div className="actions" role="region" aria-label="Build">
        <Action
            name="Road"
            title="Road: 1 wood, 1 brick"
            icon={<RoadIcon color={color} />}
            footer={<Cost cost={ROAD_COST} hand={hand} />}
            pressed={buildMode === 'road'}
            disabled={!active || legal.roads.length === 0}
            onClick={() => onBuild('road')}
        />
        <Action
            name="Settlement"
            title="Settlement, 1 point: 1 wood, 1 brick, 1 sheep, 1 wheat"
            icon={<SettlementIcon color={color} />}
            footer={<Cost cost={SETTLEMENT_COST} hand={hand} />}
            pressed={buildMode === 'settlement'}
            disabled={!active || legal.settlements.length === 0}
            onClick={() => onBuild('settlement')}
        />
        <Action
            name="City"
            title="City in place of a settlement, 2 points: 2 wheat, 3 ore"
            icon={<CityIcon color={color} />}
            footer={<Cost cost={CITY_COST} hand={hand} />}
            pressed={buildMode === 'city'}
            disabled={!active || legal.cities.length === 0}
            onClick={() => onBuild('city')}
        />
        <Action
            name="Card"
            label="Buy a card"
            title={`Development card: 1 sheep, 1 wheat, 1 ore (${deckCount} left)`}
            icon={<DevCardIcon />}
            footer={<Cost cost={DEV_CARD_COST} hand={hand} />}
            disabled={!active || !legal.can_buy_dev_card}
            onClick={onBuyCard}
        />
        <Action
            name="Trade"
            title="Trade with the players or the bank"
            icon={<TradeIcon />}
            footer={<span className="action-note">players · bank</span>}
            pressed={trading}
            disabled={!active || !canTrade}
            onClick={onTrade}
        />
    </div>
);
