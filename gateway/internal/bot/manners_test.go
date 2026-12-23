package bot

import (
	"maps"
	"testing"
)

// offeringView has the hard bot short of ore for a city, with wood to spare.
func offeringView() View {
	view := cityView()
	view.Private.Resources = map[string]int{"ore": 2, "wheat": 2, "wood": 3}
	view.Public.Game.Bank["ore"] = 10
	return view
}

func TestAnOfferNobodyTookIsNotRepeatedForThreeTurns(t *testing.T) {
	view := offeringView()
	manners := &Manners{}
	manners.Note(Action{"roll_dice", nil})

	first := DecideWith(view, false, "hard", nil, manners)
	if first.Name != "offer_trade" {
		t.Fatalf("no offer: %v", first)
	}
	manners.Note(*first)
	for turn := range offerPause {
		manners.Note(Action{"roll_dice", nil})
		if again := DecideWith(view, false, "hard", nil, manners); again.Name == "offer_trade" &&
			maps.Equal(again.Payload["give"].(map[string]int), first.Payload["give"].(map[string]int)) {
			t.Fatalf("turn %d: asked again: %v", turn, again)
		}
	}
	manners.Note(Action{"roll_dice", nil})
	if again := DecideWith(view, false, "hard", nil, manners); again.Name != "offer_trade" {
		t.Fatalf("never asks again: %v", again)
	}
	// Without manners it asks every turn
	if again := Decide(view, false, "hard", nil); again.Name != "offer_trade" {
		t.Fatalf("unexpected action: %v", again)
	}
}

func TestATakenOfferIsForgotten(t *testing.T) {
	manners := &Manners{}
	manners.Note(Action{"offer_trade", map[string]any{"give": map[string]int{"wood": 1}, "get": map[string]int{"ore": 1}}})
	if !manners.refused("wood", "ore") {
		t.Fatal("the offer was not remembered")
	}
	manners.Note(Action{"confirm_trade", map[string]any{"partner": 1}})
	if manners.refused("wood", "ore") {
		t.Fatal("a traded offer counts as refused")
	}
}

func TestMannersTradeWithTheLeastDangerousPlayer(t *testing.T) {
	view := offeringView()
	view.Public.Game.TradeOffer = &Offer{
		ProposerSeat: 0, Give: map[string]int{"wood": 1}, Get: map[string]int{"ore": 1},
	}
	others := len(view.Public.Players) - 1
	for seat := 1; seat <= others; seat++ {
		view.Public.Game.TradeOffer.AcceptedSeats = append(view.Public.Game.TradeOffer.AcceptedSeats, seat)
	}
	view.Public.Players[1].VictoryPoints = 7

	if action := Decide(view, false, "hard", nil); action.Name != "confirm_trade" || action.Payload["partner_seat"] != 1 {
		t.Fatalf("plain hard takes the first: %v", action)
	}
	if action := DecideWith(view, false, "hard", nil, &Manners{}); action.Name != "confirm_trade" || action.Payload["partner_seat"] != 2 {
		t.Fatalf("unexpected action: %v", action)
	}
	// Nobody trades with a player about to win
	for seat := 1; seat <= others; seat++ {
		view.Public.Players[seat].VictoryPoints = 9
	}
	if action := DecideWith(view, false, "hard", nil, &Manners{}); action.Name == "confirm_trade" {
		t.Fatalf("traded with a player about to win: %v", action)
	}
}

func TestMannersTakeAGenerousOffer(t *testing.T) {
	view := offeringView()
	view.Private.Resources["wood"] = 2 // the extra card must not take the hand over seven
	view.Public.Game.TradeOffer = &Offer{
		ProposerSeat: 1, Give: map[string]int{"brick": 2}, Get: map[string]int{"wood": 1},
	}
	if action := Decide(view, false, "hard", nil); action.Payload["accept"] != false {
		t.Fatalf("plain hard took it: %v", action)
	}
	if action := DecideWith(view, false, "hard", nil, &Manners{}); action.Payload["accept"] != true {
		t.Fatalf("refused two cards for one: %v", action)
	}
}
