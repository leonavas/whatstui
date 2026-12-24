package main

// Who may change what's stored: a message's id says nothing of who sends
// it, and everyone in a group knows the ids of the others' messages.

import (
	"context"
	"database/sql"
	"errors"
	"time"

	"go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
)

func (b *Bridge) sameSender(stored string, sender types.JID) bool {
	j, err := types.ParseJID(stored)
	return err == nil && !j.IsEmpty() && !sender.IsEmpty() && b.norm(j) == b.norm(sender)
}

// mayMutate: an edit or a deletion comes from the message's author; in a
// group, a current admin may delete anyone's.
func (b *Bridge) mayMutate(e *events.Message, pm *waE2E.ProtocolMessage) bool {
	chat := b.norm(e.Info.Chat)
	key := pm.GetKey()
	if key.GetID() == "" {
		return false
	}
	if key.GetRemoteJID() != "" {
		j, err := types.ParseJID(key.GetRemoteJID())
		if err != nil || b.norm(j) != chat {
			return false
		}
	}
	var sender, text string
	var fromMe bool
	if b.db.QueryRow(`SELECT sender, from_me, text FROM messages WHERE chat = ? AND id = ?`,
		chat.String(), key.GetID()).Scan(&sender, &fromMe, &text) != nil || isRevoked(text) {
		return false
	}
	if (e.Info.IsFromMe && fromMe) || (!e.Info.IsFromMe && !fromMe && b.sameSender(sender, e.Info.Sender)) {
		return true
	}
	if pm.GetType() != waE2E.ProtocolMessage_REVOKE || chat.Server != types.GroupServer {
		return false
	}
	// For an admin revoke, the participant must identify the target author.
	participant, err := types.ParseJID(key.GetParticipant())
	if err != nil || !b.sameSender(sender, participant) {
		return false
	}
	actor := e.Info.Sender
	if e.Info.IsFromMe {
		actor = b.me()
	}
	ctx, cancel := context.WithTimeout(b.ctx, 5*time.Second)
	defer cancel()
	g, err := b.cli.GetGroupInfo(ctx, e.Info.Chat)
	if err != nil || g == nil {
		return false
	}
	for _, p := range g.Participants {
		if (p.IsAdmin || p.IsSuperAdmin) && (b.sameSender(p.JID.String(), actor) ||
			b.sameSender(p.PhoneNumber.String(), actor) || b.sameSender(p.LID.String(), actor)) {
			return true
		}
	}
	return false
}

// mayReplace: a message with the id of one stored takes its place only from
// the same author, and never brings back a deleted one. The text to keep is
// the stored one's when it was edited: a history sync's copy is older.
func (b *Bridge) mayReplace(chat, id string, sender types.JID, fromMe bool) (keep string, ok bool) {
	var owner, text string
	var mine bool
	err := b.db.QueryRow(`SELECT sender, from_me, text FROM messages WHERE chat = ? AND id = ?`, chat, id).Scan(&owner, &mine, &text)
	if errors.Is(err, sql.ErrNoRows) {
		return "", true
	}
	if err != nil || isRevoked(text) || mine != fromMe || !fromMe && !b.sameSender(owner, sender) {
		return "", false
	}
	if trimEdited(text) != text {
		keep = text
	}
	return keep, true
}
