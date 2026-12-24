package main

import (
	"os"
	"testing"
	"time"

	"go.mau.fi/whatsmeow/proto/waCommon"
	"go.mau.fi/whatsmeow/proto/waE2E"
	"google.golang.org/protobuf/proto"
)

func timed(text string, secs uint32, set int64) *waE2E.Message {
	return &waE2E.Message{ExtendedTextMessage: &waE2E.ExtendedTextMessage{Text: proto.String(text),
		ContextInfo: &waE2E.ContextInfo{Expiration: proto.Uint32(secs), EphemeralSettingTimestamp: proto.Int64(set)}}}
}

func TestDisappearingMessages(t *testing.T) {
	b := testBridge(t)
	chat, now := ana.String(), time.Now().Unix()
	b.message(incoming(ana, ana, "1", timed("secret", 3600, now-10)), 1, 0)
	b.message(incoming(ana, ana, "kept", timed("keep me", 3600, now-10)), 1, 0)
	b.message(incoming(ana, ana, "k", &waE2E.Message{KeepInChatMessage: &waE2E.KeepInChatMessage{
		Key: &waCommon.MessageKey{ID: proto.String("kept")}, KeepType: waE2E.KeepType_KEEP_FOR_ALL.Enum()}}), 1, 0)
	reply := &waE2E.Message{ExtendedTextMessage: &waE2E.ExtendedTextMessage{Text: proto.String("ok"),
		ContextInfo: &waE2E.ContextInfo{StanzaID: proto.String("1"), Participant: proto.String(chat), QuotedMessage: words("secret")}}}
	b.message(incoming(ana, ana, "2", reply), 1, 0)
	thumb := placeThumb(chat, "1")
	if err := writeRaw(thumb, []byte("x")); err != nil {
		t.Fatal(err)
	}

	b.expireMessages()
	if !b.stillHere(chat, "1") {
		t.Fatal("it left before its time")
	}
	b.db.Exec(`UPDATE messages SET expires_at = 1 WHERE expires_at > 0`)
	b.expireMessages()
	if b.stillHere(chat, "1") {
		t.Error("it stayed past its time")
	}
	if !b.stillHere(chat, "kept") {
		t.Error("a kept one left")
	}
	if m := b.load(chat, "2"); m == nil || m.Quote != "" || m.QuoteID != "" {
		t.Errorf("a reply still quotes it: %+v", m)
	}
	if _, err := os.Stat(thumb); err == nil {
		t.Error("its files stayed")
	}

	// One that comes too late isn't shown at all.
	late := incoming(ana, ana, "late", timed("old", 60, now-10))
	late.Info.Timestamp = time.Now().Add(-time.Hour)
	if b.message(late, 1, 0) != nil || b.stillHere(chat, "late") {
		t.Error("an expired message was stored")
	}
}

// What's sent to a chat with a timer carries it.
func TestOutgoingTimer(t *testing.T) {
	b := testBridge(t)
	now := time.Now().Unix()
	if m := words("hi"); b.outgoingDeadline(ana.String(), m, now) != 0 || m.Conversation == nil {
		t.Fatal("a timer out of nowhere")
	}
	b.message(incoming(ana, ana, "1", timed("x", 86400, now-10)), 1, 0)
	m := words("hi")
	if got := b.outgoingDeadline(ana.String(), m, now); got != now+86400 {
		t.Fatalf("leaves at %d, want %d", got, now+86400)
	}
	if x := m.GetExtendedTextMessage(); x.GetText() != "hi" || x.GetContextInfo().GetExpiration() != 86400 {
		t.Fatalf("sent as %v", m)
	}
	// Turned off by the other one; an older setting doesn't undo it.
	off := change(waE2E.ProtocolMessage_EPHEMERAL_SETTING, "", nil)
	off.ProtocolMessage.EphemeralSettingTimestamp = proto.Int64(now)
	b.message(incoming(ana, ana, "2", off), 1, 0)
	b.message(incoming(ana, ana, "3", timed("late", 86400, now-10)), 1, 0)
	if b.outgoingDeadline(ana.String(), words("hi"), now) != 0 {
		t.Fatal("still on")
	}
}
