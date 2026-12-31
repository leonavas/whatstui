package main

// One person, one chat: a chat stored under someone's hidden id (@lid)
// before their number was known moves into the number's.

import (
	"os"
	"path/filepath"
	"strings"

	"go.mau.fi/whatsmeow/types"
)

// mergeLIDs merges every chat still under a hidden id whose number is known.
func (b *Bridge) mergeLIDs() {
	rows, err := b.db.Query(`SELECT jid FROM chats WHERE jid LIKE '%@lid'`)
	if err != nil {
		return
	}
	var lids []types.JID
	for rows.Next() {
		var s string
		if rows.Scan(&s) == nil {
			if j, err := types.ParseJID(s); err == nil {
				lids = append(lids, j)
			}
		}
	}
	rows.Close()
	b.mergeLID(lids...)
}

func (b *Bridge) mergeLID(jids ...types.JID) {
	for _, j := range jids {
		if j.Server != types.HiddenUserServer {
			continue
		}
		lid, one := j.ToNonAD().String(), 0
		if b.db.QueryRow(`SELECT 1 FROM chats WHERE jid = ?`, lid).Scan(&one) != nil {
			continue
		}
		if pn := b.norm(j).String(); pn != lid {
			if err := b.mergeChat(lid, pn); err != nil {
				logf("merge %s into %s: %v", lid, pn, err)
			}
		}
	}
}

func (b *Bridge) mergeChat(from, to string) error {
	tx, err := b.db.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	for _, q := range []string{
		`UPDATE OR IGNORE chats SET jid = ?2 WHERE jid = ?1`,
		`UPDATE chats AS t SET
			name = CASE WHEN t.name = '' THEN f.name ELSE t.name END,
			last_ts = max(t.last_ts, f.last_ts),
			unread = t.unread + f.unread,
			marked = max(t.marked, f.marked),
			pinned = max(t.pinned, f.pinned),
			archived = min(t.archived, f.archived),
			mute_until = CASE WHEN t.mute_until = 0 THEN f.mute_until ELSE t.mute_until END,
			wa_jid = CASE WHEN t.wa_jid = '' THEN f.wa_jid ELSE t.wa_jid END,
			fav_id = CASE WHEN t.favorite = 0 THEN f.fav_id ELSE t.fav_id END,
			favorite = CASE WHEN t.favorite = 0 THEN f.favorite ELSE t.favorite END,
			cleared = max(t.cleared, f.cleared),
			verified = CASE WHEN t.verified = '' THEN f.verified ELSE t.verified END,
			biz_name = CASE WHEN t.biz_name = '' THEN f.biz_name ELSE t.biz_name END
			FROM chats AS f WHERE t.jid = ?2 AND f.jid = ?1`,
		`DELETE FROM chats WHERE jid = ?1`,
		`UPDATE chats SET wa_jid = ?1 WHERE jid = ?2 AND wa_jid = ''`,
		`UPDATE messages SET sender = ?2 WHERE chat = ?1 AND sender = ?1`,
		`UPDATE messages SET quote_from = ?2 WHERE chat = ?1 AND quote_from = ?1`,
		`UPDATE OR IGNORE reactions SET sender = ?2 WHERE chat = ?1 AND sender = ?1`,
		`UPDATE OR IGNORE votes SET voter = ?2 WHERE chat = ?1 AND voter = ?1`,
		`UPDATE OR IGNORE receipts SET user = ?2 WHERE chat = ?1 AND user = ?1`,
	} {
		if _, err := tx.Exec(q, from, to); err != nil {
			return err
		}
	}
	for _, t := range []string{"messages", "media", "reactions", "votes", "receipts", "places"} {
		if _, err := tx.Exec(`UPDATE OR IGNORE `+t+` SET chat = ? WHERE chat = ?`, to, from); err != nil {
			return err
		}
		if _, err := tx.Exec(`DELETE FROM `+t+` WHERE chat = ?`, from); err != nil {
			return err
		}
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	if s := b.disappearing(from); s.TS > 0 {
		b.setDisappearing(to, s.Seconds, s.TS)
		b.db.Exec(`DELETE FROM meta WHERE k = ?`, "disappearing:"+from)
	}
	moveMedia(from, to)
	logf("merged %s into %s", from, to)
	emit(map[string]any{"t": "merged", "chat": from, "into": to})
	b.dirty.Store(true)
	return nil
}

// moveMedia renames what's already downloaded: the files go by their chat.
func moveMedia(from, to string) {
	entries, _ := os.ReadDir(mediaDir())
	for _, e := range entries {
		if rest, ok := strings.CutPrefix(e.Name(), fileKey(from+"_")); ok {
			os.Rename(filepath.Join(mediaDir(), e.Name()), filepath.Join(mediaDir(), fileKey(to+"_")+rest))
		}
	}
}
