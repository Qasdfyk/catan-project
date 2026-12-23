package bot

// offerPause is how many of its own turns a bot waits before it repeats an
// offer nobody took.
const offerPause = 3

// Manners is what a bot remembers to be good company at a table with people:
// its own offers that led to no trade. The hard level plans each move from the
// state alone, so without this it asks for the same card every turn: in
// tournaments of four hard bots each made 18 offers a game, 2 of them were
// taken and half of the rest were repeats.
//
// The same rules, for the bots of the analysis engine: ZooTrading::manners in
// catan-analysis-engine's zoo.hpp. A nil Manners is the hard level without them,
// which is how the zoo plays its tournaments.
type Manners struct {
	turn  int
	unmet []unmetOffer
}

type unmetOffer struct {
	turn      int
	give, get string
}

// Note keeps up with the bot's own moves; call it for every move sent.
func (m *Manners) Note(action Action) {
	if m == nil {
		return
	}
	switch action.Name {
	case "roll_dice":
		m.turn++
	case "offer_trade":
		m.unmet = append(m.unmet, unmetOffer{m.turn, single(action.Payload["give"]), single(action.Payload["get"])})
	case "confirm_trade":
		if len(m.unmet) > 0 {
			m.unmet = m.unmet[:len(m.unmet)-1]
		}
	}
}

// single names the resource of a one-card side of an offer.
func single(side any) string {
	cards, _ := side.(map[string]int)
	for resource := range cards {
		return resource
	}
	return ""
}

// refused says if nobody took this offer lately.
func (m *Manners) refused(give, get string) bool {
	for _, offer := range m.unmet {
		if offer.give == give && offer.get == get && m.turn-offer.turn <= offerPause {
			return true
		}
	}
	return false
}
