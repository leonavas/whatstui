package main

import (
	"context"
	"database/sql"
	"path/filepath"
	"testing"
	"time"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/proto/waCommon"
	"go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/store"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
	waLog "go.mau.fi/whatsmeow/util/log"
	"google.golang.org/protobuf/proto"
)

var (
	meJID = types.NewJID("5511900000000", types.DefaultUserServer)
	ana   = types.NewJID("5511911111111", types.DefaultUserServer)
	bia   = types.NewJID("5511922222222", types.DefaultUserServer)
	group = types.NewJID("120363000000000000", types.GroupServer)
)

func testBridge(t *testing.T) *Bridge {
	t.Helper()
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	db, err := sql.Open("sqlite3", "file:"+filepath.Join(t.TempDir(), "test.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	if _, err := db.Exec(schema); err != nil {
		t.Fatal(err)
	}
	me := meJID
	b := &Bridge{cli: whatsmeow.NewClient(&store.Device{ID: &me}, waLog.Noop), db: db, dir: t.TempDir(), ctx: context.Background(), bizDue: make(chan struct{}, 1)}
	return b
}

func incoming(chat, sender types.JID, id string, m *waE2E.Message) *events.Message {
	return &events.Message{Message: m, Info: types.MessageInfo{
		ID: id, Timestamp: time.Now(),
		MessageSource: types.MessageSource{Chat: chat, Sender: sender, IsFromMe: sender == meJID, IsGroup: chat.Server == types.GroupServer},
	}}
}

func words(s string) *waE2E.Message { return &waE2E.Message{Conversation: proto.String(s)} }

func change(kind waE2E.ProtocolMessage_Type, id string, edited *waE2E.Message) *waE2E.Message {
	return &waE2E.Message{ProtocolMessage: &waE2E.ProtocolMessage{Type: kind.Enum(), Key: &waCommon.MessageKey{ID: proto.String(id)}, EditedMessage: edited}}
}

// In a group, only its author changes a message, whoever knows its id.
func TestOnlyTheAuthorChangesAMessage(t *testing.T) {
	b := testBridge(t)
	b.message(incoming(group, ana, "1", words("hi")), 1, 0)
	text := func() string { return b.load(group.String(), "1").Text }

	b.message(incoming(group, bia, "x", change(waE2E.ProtocolMessage_MESSAGE_EDIT, "1", words("forged"))), 1, 0)
	b.message(incoming(group, bia, "1", words("forged")), 1, 0)
	if text() != "hi" {
		t.Fatalf("someone else changed it: %q", text())
	}
	b.message(incoming(group, ana, "y", change(waE2E.ProtocolMessage_MESSAGE_EDIT, "1", words("hello"))), 1, 0)
	if text() != "hello"+editedMark {
		t.Fatalf("its author's edit: %q", text())
	}
	b.message(incoming(group, ana, "1", words("hi")), 1, 0)
	if text() != "hello"+editedMark {
		t.Fatalf("an older copy undid the edit: %q", text())
	}
	b.message(incoming(group, ana, "z", change(waE2E.ProtocolMessage_REVOKE, "1", nil)), 1, 0)
	if !isRevoked(text()) {
		t.Fatalf("its author's deletion: %q", text())
	}
	b.message(incoming(group, ana, "1", words("hi")), 1, 0)
	if !isRevoked(text()) {
		t.Fatalf("a deleted message came back: %q", text())
	}
}
