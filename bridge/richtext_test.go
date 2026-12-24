package main

import (
	"testing"

	"go.mau.fi/whatsmeow/proto/waAICommon"
	"go.mau.fi/whatsmeow/proto/waAICommonDeprecated"
	"go.mau.fi/whatsmeow/proto/waE2E"
	"google.golang.org/protobuf/proto"
)

func TestRichText(t *testing.T) {
	unified := &waE2E.Message{RichResponseMessage: &waE2E.AIRichResponseMessage{UnifiedResponse: &waAICommon.AIRichResponseUnifiedResponse{
		Data: []byte(`{"sections":[{"view":{"text":"**Hi**"}},{"view":{"text":"there"}}]}`)}}}
	older := &waE2E.Message{RichResponseMessage: &waE2E.AIRichResponseMessage{Submessages: []*waAICommonDeprecated.AIRichResponseSubMessage{{MessageText: proto.String("Hi")}}}}
	for _, c := range []struct {
		m    *waE2E.Message
		want string
	}{{unified, "*Hi*\n\nthere"}, {older, "Hi"}} {
		if got, ok := textOf(c.m); !ok || got != c.want {
			t.Errorf("%q, want %q", got, c.want)
		}
	}
	if _, ok := textOf(&waE2E.Message{RichResponseMessage: &waE2E.AIRichResponseMessage{}}); ok {
		t.Error("an empty answer shows")
	}
}
