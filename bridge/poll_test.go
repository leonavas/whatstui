package main

import (
	"testing"
	"time"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/proto/waE2E"
	"google.golang.org/protobuf/proto"
)

func pollMsg(most uint32, options ...string) *waE2E.Message {
	x := &waE2E.PollCreationMessage{Name: proto.String("Lunch?"), SelectableOptionsCount: proto.Uint32(most)}
	for _, o := range options {
		x.Options = append(x.Options, &waE2E.PollCreationMessage_Option{OptionName: proto.String(o)})
	}
	return &waE2E.Message{PollCreationMessageV3: x}
}

func TestPollTally(t *testing.T) {
	b := testBridge(t)
	chat, now := group.String(), time.Now().Unix()
	m := b.message(incoming(group, ana, "p", pollMsg(1, "Pizza", "Sushi")), 1, 0)
	if m == nil || m.Poll == nil || m.Poll.Multi || len(m.Poll.Options) != 2 || m.Text != "📊 Lunch?" {
		t.Fatalf("stored as %+v", m)
	}
	vote := func(who string, ts int64, picks ...string) {
		b.vote(chat, "p", who, whatsmeow.HashPollOptions(picks), ts)
	}
	vote(ana.String(), now, "Pizza")
	vote(bia.String(), now, "Pizza")
	vote(meJID.String(), now, "Sushi")
	vote(bia.String(), now+5, "Sushi")
	vote(bia.String(), now+1, "Pizza")

	o := b.load(chat, "p").Poll.Options
	if o[0].Count != 1 || o[0].Mine || o[0].By[0].JID != ana.String() {
		t.Errorf("Pizza: %+v", o[0])
	}
	if o[1].Count != 2 || !o[1].Mine {
		t.Errorf("Sushi: %+v", o[1])
	}
	vote(ana.String(), now+9)
	if o := b.load(chat, "p").Poll.Options; o[0].Count != 0 {
		t.Errorf("a vote taken back still counts: %+v", o[0])
	}

	b.message(incoming(group, ana, "r", change(waE2E.ProtocolMessage_REVOKE, "p", nil)), 1, 0)
	if b.load(chat, "p").Poll != nil {
		t.Error("a deleted poll shows")
	}
}

// Votes that come before the poll (history syncs go newest first) wait for it.
func TestVoteBeforeItsPoll(t *testing.T) {
	b := testBridge(t)
	b.vote(group.String(), "p", bia.String(), whatsmeow.HashPollOptions([]string{"Sushi"}), time.Now().Unix())
	if m := b.message(incoming(group, ana, "p", pollMsg(0, "Pizza", "Sushi")), 1, 0); !m.Poll.Multi || m.Poll.Options[1].Count != 1 {
		t.Fatalf("%+v", m.Poll)
	}
}
