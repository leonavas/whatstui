package main

import (
	"fmt"
	"os"
	"testing"

	"go.mau.fi/whatsmeow/appstate"
	"go.mau.fi/whatsmeow/types"
)

var anaLID = types.NewJID("111222333444555", types.HiddenUserServer)

// A chat split in two, by the hidden id and by the number, is one again.
func TestMergeChat(t *testing.T) {
	b := testBridge(t)
	lid, pn := anaLID.String(), ana.String()
	b.message(incoming(anaLID, meJID, "out", words("good afternoon")), 1, 0)
	b.message(incoming(anaLID, anaLID, "both", words("hello")), 1, 0)
	b.react(lid, "out", lid, "👍", 1)
	b.setDisappearing(lid, 3600, 10)
	b.db.Exec(`UPDATE chats SET pinned = 7, unread = 1 WHERE jid = ?`, lid)
	b.message(incoming(ana, ana, "both", words("hello")), 1, 0)
	b.message(incoming(ana, ana, "in", words("hi")), 1, 0)
	b.db.Exec(`UPDATE chats SET unread = 1 WHERE jid = ?`, pn)
	old := mediaFile(lid, "out", "image/jpeg")
	if err := writeRaw(old, []byte("x")); err != nil {
		t.Fatal(err)
	}

	if err := b.mergeChat(lid, pn); err != nil {
		t.Fatal(err)
	}
	chats := b.chats()
	if len(chats) != 1 || chats[0].JID != pn || !chats[0].Pinned || chats[0].Unread != 2 {
		t.Fatalf("chats: %+v", chats)
	}
	ms := b.query(`WHERE chat = ?`, pn)
	if len(ms) != 3 {
		t.Fatalf("%d messages, want 3", len(ms))
	}
	for _, m := range ms {
		if !m.FromMe && m.Sender != pn {
			t.Errorf("%s still from %s", m.ID, m.Sender)
		}
	}
	if m := b.load(pn, "out"); m == nil || len(m.Reactions) != 1 {
		t.Errorf("the reaction was lost: %+v", m)
	}
	if b.disappearing(pn).Seconds != 3600 {
		t.Error("the timer was lost")
	}
	if _, err := os.Stat(mediaFile(pn, "out", "image/jpeg")); err != nil {
		t.Error("the downloaded file was left behind")
	}
}

// Without a chat under the number, the hidden id's becomes it.
func TestMergeIntoNewChat(t *testing.T) {
	b := testBridge(t)
	b.message(incoming(anaLID, meJID, "out", words("hi")), 1, 0)
	if err := b.mergeChat(anaLID.String(), ana.String()); err != nil {
		t.Fatal(err)
	}
	if c := b.chats(); len(c) != 1 || c[0].JID != ana.String() || b.waJID(ana.String()) != anaLID {
		t.Fatalf("chats: %+v", c)
	}
}

// Only a copy that strayed is repaired, however deep its error comes.
func TestBrokenState(t *testing.T) {
	sent := fmt.Errorf("409 conflict (also: %w)", fmt.Errorf("failed to verify patch v6: %w", appstate.ErrMismatchingLTHash))
	if !brokenState(sent) {
		t.Error("a mismatching LTHash isn't repaired")
	}
	if brokenState(nil) || brokenState(appstate.ErrKeyNotFound) || brokenState(os.ErrDeadlineExceeded) {
		t.Error("a passing failure is repaired")
	}
}
