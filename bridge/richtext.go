package main

// Meta AI's answers: rich messages, read as their text.

import (
	"encoding/json"
	"sort"
	"strings"

	"go.mau.fi/whatsmeow/proto/waE2E"
)

// richText is the text of a Meta AI answer. Its unified response is JSON
// whose layout WhatsApp keeps changing, so every "text" in it is taken, in
// order; the older answers have it in their submessages.
func richText(r *waE2E.AIRichResponseMessage) string {
	if r == nil {
		return ""
	}
	parts := []string{}
	var data any
	if json.Unmarshal(r.GetUnifiedResponse().GetData(), &data) == nil {
		collectText(data, &parts)
	}
	if len(parts) == 0 {
		for _, s := range r.GetSubmessages() {
			if t := s.GetMessageText(); t != "" {
				parts = append(parts, t)
			}
			for _, c := range s.GetCodeMetadata().GetCodeBlocks() {
				if t := c.GetCodeContent(); t != "" {
					parts = append(parts, "```"+t+"```")
				}
			}
		}
	}
	return strings.ReplaceAll(strings.Join(parts, "\n\n"), "**", "*")
}

func collectText(v any, parts *[]string) {
	switch v := v.(type) {
	case []any:
		for _, e := range v {
			collectText(e, parts)
		}
	case map[string]any:
		if t, ok := v["text"].(string); ok && strings.TrimSpace(t) != "" {
			*parts = append(*parts, t)
		}
		keys := make([]string, 0, len(v))
		for k := range v {
			if k != "text" {
				keys = append(keys, k)
			}
		}
		sort.Strings(keys)
		for _, k := range keys {
			collectText(v[k], parts)
		}
	}
}
