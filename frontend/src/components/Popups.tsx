import { useState } from 'react';
import type { Cards, GameView, Player, PrivateState, Resource, TradeOffer } from '../types/game';
import type { SendAction } from '../net/useRoom';
import { countCards, PLAYER_COLORS, PLAYER_TEXT_COLORS } from '../utils/labels';
import { CardPicker, ResourceChoice } from './CardPicker';
import { MiniCards } from './MiniCards';
import { Popup } from './Popup';

const PlayerName = ({ player }: { player: Player }) => (
    <span className="popup-player" style={{ color: PLAYER_TEXT_COLORS[player.color] }}>
        <span className="swatch" style={{ background: PLAYER_COLORS[player.color] }} />
        {player.name}
    </span>
);

interface DiscardPopupProps {
    required: number;
    limit: number;
    resources: PrivateState['resources'];
    send: SendAction;
}

export const DiscardPopup = ({ required, limit, resources, send }: DiscardPopupProps) => {
    const [chosen, setChosen] = useState<Cards>({});
    const total = countCards(chosen);
    return (
        <Popup
            urgent
            label="Discard cards"
            title={`Discard ${required} cards`}
            note={`A 7 was rolled and you hold more than ${limit} cards. Click the ones to give up.`}
        >
            <CardPicker label="Discard" cards={chosen} limits={resources} maxTotal={required} onChange={setChosen} />
            <div className="popup-buttons">
                <button className="primary" disabled={total !== required} onClick={() => send('discard', { cards: chosen })}>
                    Discard ({total}/{required})
                </button>
            </div>
        </Popup>
    );
};

interface StealPopupProps {
    targets: number[];
    players: Player[];
    send: SendAction;
}

export const StealPopup = ({ targets, players, send }: StealPopupProps) => (
    <Popup urgent label="Steal" title="Whom do you rob?" note="You take one random card.">
        <div className="victims">
            {targets.map((seat) => {
                const player = players[seat];
                return (
                    <button
                        key={seat}
                        className="victim"
                        style={{ borderColor: PLAYER_TEXT_COLORS[player.color] }}
                        onClick={() => send('steal', { victim_seat: seat })}
                    >
                        <PlayerName player={player} />
                        <span className="muted">
                            {player.card_count} {player.card_count === 1 ? 'card' : 'cards'} · {player.victory_points} VP
                        </span>
                    </button>
                );
            })}
        </div>
    </Popup>
);

/** The two sides of a trade, always from the viewer's side: what leaves the hand on the left. */
const Terms = ({ give, get }: { give: Cards; get: Cards }) => (
    <div className="terms-row">
        <span><small>You give</small><MiniCards cards={give} /></span>
        <span className="terms-arrow" aria-hidden="true">⇄</span>
        <span><small>You get</small><MiniCards cards={get} /></span>
    </div>
);

interface OfferPopupProps {
    offer: TradeOffer;
    players: Player[];
    mine: PrivateState;
    send: SendAction;
    /** Declines this offer and all that follow; without it the button is not there. */
    onDeclineAll?: () => void;
}

/** Someone else's offer, kept low so the board stays in view. Gone once declined: nothing is left to decide. */
export const OfferPopup = ({ offer, players, mine, send, onDeclineAll }: OfferPopupProps) => {
    const proposer = players[offer.proposer_seat];
    const accepted = offer.accepted_seats.includes(mine.seat);
    const canPay = Object.entries(offer.get).every(
        ([resource, amount]) => (mine.resources[resource as Resource] ?? 0) >= (amount ?? 0),
    );
    if (offer.declined_seats.includes(mine.seat)) return null;

    return (
        <Popup
            urgent={!accepted}
            label="Trade offer"
            title={<><PlayerName player={proposer} /> offers a trade</>}
            note={accepted
                ? `You accepted. ${proposer.name} picks whom to trade with…`
                : canPay ? undefined : 'You do not have the cards for it.'}
        >
            <div className="offer-row">
                <Terms give={offer.get} get={offer.give} />
                <div className="popup-buttons">
                    <button onClick={() => send('respond_trade', { accept: false })}>Decline</button>
                    <button
                        className="primary"
                        aria-pressed={accepted}
                        disabled={!canPay || accepted}
                        onClick={() => send('respond_trade', { accept: true })}
                    >Accept</button>
                </div>
            </div>
            {onDeclineAll && !accepted && (
                <button className="link popup-link" onClick={onDeclineAll}>Always decline offers</button>
            )}
        </Popup>
    );
};

/** The viewer's own offer and what each of the others answered. */
export const OwnOfferPopup = ({ offer, players, mine, send }: OfferPopupProps) => {
    const others = players.filter((player) => player.seat !== mine.seat);
    const answered = offer.accepted_seats.length > 0;
    return (
        <Popup
            urgent={answered}
            label="Trade offer"
            title="Your offer"
            note={offer.declined_seats.length === others.length
                ? 'Everyone declined.'
                : answered ? 'Pick whom to trade with.' : 'Waiting for answers…'}
        >
            <Terms give={offer.give} get={offer.get} />
            <ul className="answers">
                {others.map((player) => (
                    <li key={player.seat}>
                        <PlayerName player={player} />
                        {offer.accepted_seats.includes(player.seat) ? (
                            <button
                                className="primary"
                                onClick={() => send('confirm_trade', { partner_seat: player.seat })}
                            >Trade with {player.name}</button>
                        ) : (
                            <span className="muted">{offer.declined_seats.includes(player.seat) ? 'declined' : 'thinking…'}</span>
                        )}
                    </li>
                ))}
            </ul>
            <div className="popup-buttons">
                <button onClick={() => send('cancel_trade')}>Withdraw</button>
            </div>
        </Popup>
    );
};

export type TradeWith = 'players' | 'bank';

interface TradePopupProps {
    mine: PrivateState;
    bank: GameView['bank'];
    /** The side shown; kept by the caller, so it opens where it was left. */
    side: TradeWith;
    onSide: (side: TradeWith) => void;
    send: SendAction;
    onClose: () => void;
}

export const TradePopup = ({ mine, bank, side, onSide, send, onClose }: TradePopupProps) => (
    <Popup label="Trade" title="Trade" onClose={onClose}>
        <div className="popup-tabs" role="tablist">
            <button role="tab" aria-selected={side === 'players'} onClick={() => onSide('players')}>With players</button>
            <button role="tab" aria-selected={side === 'bank'} onClick={() => onSide('bank')}>With the bank</button>
        </div>
        {side === 'players'
            ? <PlayerTrade mine={mine} send={send} onDone={onClose} />
            : <BankTrade mine={mine} bank={bank} send={send} />}
    </Popup>
);

const PlayerTrade = ({ mine, send, onDone }: { mine: PrivateState; send: SendAction; onDone: () => void }) => {
    const [give, setGive] = useState<Cards>({});
    const [get, setGet] = useState<Cards>({});
    return (
        <div role="group" aria-label="Offer a trade">
            <h3>You give</h3>
            <CardPicker label="Give" cards={give} limits={mine.resources} onChange={setGive} blocked={get} />
            <h3>You get</h3>
            <CardPicker label="Get" cards={get} blocked={give} onChange={setGet} />
            <div className="popup-buttons">
                <button
                    className="primary"
                    disabled={countCards(give) === 0 || countCards(get) === 0}
                    onClick={() => { send('offer_trade', { give, get }); onDone(); }}
                >Offer</button>
            </div>
        </div>
    );
};

const BankTrade = ({ mine, bank, send }: { mine: PrivateState; bank: GameView['bank']; send: SendAction }) => {
    const [give, setGive] = useState<Resource | null>(null);
    const [get, setGet] = useState<Resource | null>(null);
    const rate = (resource: Resource) => mine.trade_rates?.[resource] ?? 4;
    const tooFew = (resource: Resource) => (mine.resources[resource] ?? 0) < rate(resource);
    const ready = give !== null && get !== null && give !== get && !tooFew(give) && bank[get] > 0;
    return (
        <div role="group" aria-label="Trade with the bank">
            <h3>You give</h3>
            <ResourceChoice label="Give" value={give} onChange={setGive} note={(r) => `${rate(r)}:1`} disabled={tooFew} />
            <h3>You get</h3>
            <ResourceChoice label="Get" value={get} onChange={setGet} disabled={(r) => r === give || bank[r] === 0} />
            <div className="popup-buttons">
                <button
                    className="primary"
                    disabled={!ready}
                    onClick={() => send('trade_with_bank', { give, get })}
                >{ready ? `Trade ${rate(give)} ${give} for 1 ${get}` : 'Trade'}</button>
            </div>
        </div>
    );
};
