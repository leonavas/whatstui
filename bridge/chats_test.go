package main

import (
	"testing"
	"time"
)

// A chat goes by the newest message it still has, and a cleared one keeps
// its place.
func TestChatOrder(t *testing.T) {
	b := testBridge(t)
	at := func(secs int) time.Time { return time.Now().Add(time.Duration(secs) * time.Second) }
	for _, c := range []struct {
		id   string
		secs int
	}{{"old", -300}, {"new", -100}} {
		e := incoming(ana, ana, c.id, words(c.id))
		e.Info.Timestamp = at(c.secs)
		b.message(e, 1, 0)
	}
	e := incoming(bia, bia, "1", words("hi"))
	e.Info.Timestamp = at(-200)
	b.message(e, 1, 0)
	first := func() string { return b.chats()[0].JID }
	if first() != ana.String() {
		t.Fatal("the newest isn't first")
	}
	b.removeMsgs(ana.String(), []string{"new"})
	if first() != bia.String() {
		t.Fatal("a deleted message still orders its chat")
	}
	b.db.Exec(`UPDATE chats SET cleared = 1 WHERE jid = ?`, ana.String())
	b.removeMsgs(ana.String(), []string{"old"})
	if first() != ana.String() {
		t.Fatal("a cleared chat lost its time")
	}
}
