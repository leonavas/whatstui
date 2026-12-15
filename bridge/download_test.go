package main

import (
	"testing"

	"go.mau.fi/whatsmeow/proto/waE2E"
	"google.golang.org/protobuf/proto"
)

// A document's name reaches the TUI from a message as it comes and from
// what's stored of it.
func TestDocumentName(t *testing.T) {
	for _, c := range []struct {
		doc  *waE2E.DocumentMessage
		want string
	}{
		{&waE2E.DocumentMessage{FileName: proto.String("report.pdf"), Title: proto.String("Report")}, "report.pdf"},
		{&waE2E.DocumentMessage{Title: proto.String("Report")}, "Report"},
		{&waE2E.DocumentMessage{}, ""},
	} {
		md, part := mediaOf(&waE2E.Message{DocumentMessage: c.doc})
		if md == nil || md.Name != c.want {
			t.Fatalf("mediaOf(%v) = %+v, want the name %q", c.doc, md, c.want)
		}
		blob, err := proto.Marshal(part)
		if err != nil {
			t.Fatal(err)
		}
		stored := &Media{Kind: "document", Mime: "application/pdf"}
		stored.picture("chat", "id", partOf(blob))
		if stored.Name != c.want {
			t.Errorf("stored name %q, want %q", stored.Name, c.want)
		}
	}
	// A photo has none, nor does what was stored without its keys.
	if md, _ := mediaOf(&waE2E.Message{ImageMessage: &waE2E.ImageMessage{}}); md.Name != "" {
		t.Errorf("a photo named %q", md.Name)
	}
	(&Media{Kind: "document"}).picture("chat", "id", partOf(nil))
}

// A download asked for while an auto one goes on isn't lost with it.
func TestAskedDuringAuto(t *testing.T) {
	const key = "chat\x00asked"
	if !takeOff(key, true) {
		t.Fatal("the first one didn't start")
	}
	if takeOff(key, true) || takeOff(key, false) || takeOff(key, true) {
		t.Fatal("two at once")
	}
	if !land(key) {
		t.Error("the one asked for was lost")
	}
	if !takeOff(key, true) {
		t.Fatal("it didn't end")
	}
	if land(key) {
		t.Error("nobody asked for this one")
	}
}
