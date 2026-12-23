import type { ReactNode } from 'react';

/** Small pictures of the pieces and actions, in a 32×32 box. `color` is the player's own. */
const Icon = ({ size = 30, children }: { size?: number; children: ReactNode }) => (
    <svg className="icon" viewBox="0 0 32 32" width={size} height={size} aria-hidden="true">{children}</svg>
);

interface PieceIconProps {
    color?: string;
    size?: number;
}

const OUTLINE = { stroke: '#2a2118', strokeWidth: 1.8, strokeLinejoin: 'round' as const, strokeLinecap: 'round' as const };

export const RoadIcon = ({ color = '#a9825a', size }: PieceIconProps) => (
    <Icon size={size}>
        <line x1="6" y1="24" x2="26" y2="8" {...OUTLINE} strokeWidth={9} />
        <line x1="6" y1="24" x2="26" y2="8" stroke={color} strokeWidth={5.6} strokeLinecap="round" />
    </Icon>
);

export const SettlementIcon = ({ color = '#a9825a', size }: PieceIconProps) => (
    <Icon size={size}>
        <path d="M6 27 V15 L16 5 L26 15 V27 Z" fill={color} {...OUTLINE} />
        <path d="M13 27 V20 H19 V27" fill="rgba(0,0,0,.25)" />
    </Icon>
);

export const CityIcon = ({ color = '#a9825a', size }: PieceIconProps) => (
    <Icon size={size}>
        <path d="M3 27 V12 L10 4 L17 12 V15 H29 V27 Z" fill={color} {...OUTLINE} />
        <path d="M8 13 H12 V17 H8 Z M20 19 H24 V23 H20 Z" fill="rgba(0,0,0,.25)" />
    </Icon>
);

export const DevCardIcon = ({ size }: { size?: number }) => (
    <Icon size={size}>
        <rect x="6" y="6" width="15" height="21" rx="2.5" transform="rotate(-10 13 16)" fill="#c9b6e8" {...OUTLINE} />
        <rect x="11" y="5" width="15" height="21" rx="2.5" transform="rotate(6 18 15)" fill="#7a5bb5" {...OUTLINE} />
        <path d="M18.5 10 l1.6 3.4 3.7 .5 -2.7 2.6 .7 3.7 -3.3 -1.8 -3.3 1.8 .7 -3.7 -2.7 -2.6 3.7 -.5 Z" fill="#ffe9a8" />
    </Icon>
);

export const TradeIcon = ({ size }: { size?: number }) => (
    <Icon size={size}>
        <path d="M4 11 H20 V6 L28 13 L20 20 V15 H4 Z" transform="translate(0 -2)" fill="#5a9e4b" {...OUTLINE} />
        <path d="M28 21 H12 V16 L4 23 L12 30 V25 H28 Z" transform="translate(0 -1)" fill="#e0a83a" {...OUTLINE} />
    </Icon>
);

export const KnightIcon = ({ size }: { size?: number }) => (
    <Icon size={size}>
        <path d="M16 3 L27 7 V15 C27 22 22 27 16 29 C10 27 5 22 5 15 V7 Z" fill="#8d9db0" {...OUTLINE} />
        <path d="M16 8 V23 M11 13 H21" stroke="#fff" strokeWidth="2.6" strokeLinecap="round" />
    </Icon>
);

export const CardsIcon = ({ size }: { size?: number }) => (
    <Icon size={size}>
        <rect x="6" y="6" width="15" height="21" rx="2.5" transform="rotate(-10 13 16)" fill="#e9d7ab" {...OUTLINE} />
        <rect x="11" y="5" width="15" height="21" rx="2.5" transform="rotate(6 18 15)" fill="#c98a45" {...OUTLINE} />
    </Icon>
);

export const StarIcon = ({ size }: { size?: number }) => (
    <Icon size={size}>
        <path d="M16 3 l3.9 8.2 9 1.2 -6.6 6.2 1.7 8.9 -8 -4.4 -8 4.4 1.7 -8.9 -6.6 -6.2 9 -1.2 Z" fill="#f0c040" {...OUTLINE} />
    </Icon>
);

/** Two horns of wheat and a chest: the plenty. */
export const PlentyIcon = ({ size }: { size?: number }) => (
    <Icon size={size}>
        <rect x="4" y="14" width="24" height="13" rx="2" fill="#a9683a" {...OUTLINE} />
        <path d="M4 14 C4 6 28 6 28 14 Z" fill="#c98a45" {...OUTLINE} />
        <rect x="13.5" y="12" width="5" height="7" rx="1" fill="#f0c040" {...OUTLINE} />
    </Icon>
);

export const MonopolyIcon = ({ size }: { size?: number }) => (
    <Icon size={size}>
        <path d="M4 10 L10 16 L16 6 L22 16 L28 10 L26 26 H6 Z" fill="#f0c040" {...OUTLINE} />
        <circle cx="16" cy="21" r="2.4" fill="#b5502b" />
    </Icon>
);
