package main

// Disappearing messages: each keeps its deadline and leaves on time, its
// files and the quotes of it too; what's sent to a chat with a timer
// carries it. One kept in the chat ("Keep") stays.

import (
	"encoding/json"
	"os"
	"time"

	"go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/proto/waWeb"
	"google.golang.org/protobuf/proto"
)

func earlierDeadline(a, b int64) int64 {
	if a <= 0 {
		return b
	}
	if b <= 0 {
		return a
	}
	return min(a, b)
}

func messageDeadline(ts int64, seconds uint32) int64 {
	if seconds == 0 {
		return 0
	}
	// Bad timestamps cannot produce an unlimited lifetime or overflow.
	if ts <= 0 || ts > time.Now().Unix() {
		ts = time.Now().Unix()
	}
	return ts + int64(seconds)
}

func historyDeadline(m *waWeb.WebMessageInfo, ts int64) int64 {
	deadline := int64(m.GetEphemeralExpirationTimestamp())
	if m.GetEphemeralExpirationTimestamp() > uint64(time.Now().Unix())+uint64(^uint32(0)) {
		deadline = time.Now().Unix()
	}
	if start := m.GetEphemeralStartTimestamp(); start > 0 && start <= uint64(time.Now().Unix()) {
		ts = int64(start)
	}
	return earlierDeadline(deadline, messageDeadline(ts, m.GetEphemeralDuration()))
}

// disappearingSetting is a chat's timer and when it was set.
type disappearingSetting struct {
	Seconds uint32 `json:"seconds"`
	TS      int64  `json:"ts"`
}

func (b *Bridge) disappearing(chat string) disappearingSetting {
	var s disappearingSetting
	_ = json.Unmarshal([]byte(b.meta("disappearing:"+chat)), &s)
	return s
}

func (b *Bridge) setDisappearing(chat string, seconds uint32, ts int64) {
	// History pages without a setting must not undo a live update.
	if ts <= 0 || ts > time.Now().Unix()+300 {
		return
	}
	old := b.disappearing(chat)
	if old.TS > ts {
		return
	}
	data, _ := json.Marshal(disappearingSetting{seconds, ts})
	b.setMeta("disappearing:"+chat, string(data))
}

// outgoingDeadline puts the chat's timer on a message being sent, and says
// when it leaves; 0 without one.
func (b *Bridge) outgoingDeadline(chat string, m *waE2E.Message, ts int64) int64 {
	s := b.disappearing(chat)
	if s.Seconds == 0 {
		return 0
	}
	ci := contextOf(m)
	if ci == nil {
		ci = &waE2E.ContextInfo{}
	}
	ci.Expiration = proto.Uint32(s.Seconds)
	ci.EphemeralSettingTimestamp = proto.Int64(s.TS)
	if m.Conversation != nil {
		m.ExtendedTextMessage = &waE2E.ExtendedTextMessage{Text: m.Conversation}
		m.Conversation = nil
	}
	setContext(m, ci)
	return messageDeadline(ts, s.Seconds)
}

// keep marks a message as kept in the chat, or lets it go again.
func (b *Bridge) keep(chat, id string, t waE2E.KeepType) {
	switch t {
	case waE2E.KeepType_KEEP_FOR_ALL:
		b.db.Exec(`UPDATE messages SET kept = 1 WHERE chat = ? AND id = ?`, chat, id)
	case waE2E.KeepType_UNDO_KEEP_FOR_ALL:
		b.db.Exec(`UPDATE messages SET kept = 0 WHERE chat = ? AND id = ?`, chat, id)
	}
}

func (b *Bridge) expiryLoop() {
	for range time.Tick(time.Second) {
		b.expireMessages()
	}
}

// expireMessages removes the ones past their deadline.
func (b *Bridge) expireMessages() {
	rows, err := b.db.Query(`SELECT messages.chat, messages.id, COALESCE(media.mime, '') FROM messages LEFT JOIN media USING (chat, id)
		WHERE expires_at > 0 AND expires_at <= ? AND kept = 0`, time.Now().Unix())
	if err != nil {
		return
	}
	byChat := map[string][]string{}
	var files []string
	for rows.Next() {
		var chat, id, mime string
		if rows.Scan(&chat, &id, &mime) == nil {
			byChat[chat] = append(byChat[chat], id)
			path := mediaFile(chat, id, mime)
			files = append(files, path, path+".thumb.jpg", path+".frame.jpg", placeThumb(chat, id))
		}
	}
	rows.Close()
	for _, f := range files {
		os.Remove(f)
	}
	for chat, ids := range byChat {
		var replies []string
		for _, id := range ids {
			replies = append(replies, b.unquote(chat, id)...)
		}
		b.removeMsgs(chat, ids)
		// The chat stays listed, also empty, as on the phone.
		b.db.Exec(`UPDATE chats SET cleared = 1, unread = min(unread, (SELECT count(*) FROM messages WHERE chat = ?1 AND from_me = 0)) WHERE jid = ?1`, chat)
		for _, id := range replies {
			b.emitMsg(chat, id)
		}
	}
}

// unquote takes a message out of the replies to it, and says which they are.
func (b *Bridge) unquote(chat, id string) []string {
	rows, err := b.db.Query(`UPDATE messages SET quote = '', quote_from = '', quote_id = '' WHERE chat = ? AND quote_id = ? RETURNING id`, chat, id)
	if err != nil {
		return nil
	}
	defer rows.Close()
	var ids []string
	for rows.Next() {
		var r string
		if rows.Scan(&r) == nil {
			ids = append(ids, r)
		}
	}
	return ids
}
