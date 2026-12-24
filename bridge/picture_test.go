package main

import (
	"bytes"
	"errors"
	"image"
	"image/jpeg"
	"os"
	"path/filepath"
	"testing"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/proto/waE2E"
	"google.golang.org/protobuf/proto"
)

func jpegOf(t *testing.T, w, h int) []byte {
	t.Helper()
	var buf bytes.Buffer
	if err := jpeg.Encode(&buf, image.NewGray(image.Rect(0, 0, w, h)), nil); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func TestPictureRules(t *testing.T) {
	webp := func(side int) []byte {
		b := append([]byte("RIFF\x00\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x00\x00\x00\x00"), make([]byte, 6)...)
		n := side - 1
		copy(b[24:], []byte{byte(n), byte(n >> 8), byte(n >> 16), byte(n), byte(n >> 8), byte(n >> 16)})
		return b
	}
	for name, c := range map[string]struct {
		rule pictureRule
		data []byte
		want bool
	}{
		"thumbnail":       {thumbRule, jpegOf(t, 100, 80), true},
		"large thumbnail": {thumbRule, jpegOf(t, 1700, 1700), false},
		"not a picture":   {thumbRule, []byte("#EXTM3U"), false},
		"nothing":         {thumbRule, nil, false},
		"sticker":         {stickerRule, webp(512), true},
		"large sticker":   {stickerRule, webp(5000), false},
	} {
		if got := c.rule.ok(c.data); got != c.want {
			t.Errorf("%s: %v, want %v", name, got, c.want)
		}
	}
}

// What a download brings is kept whole, or refused and nothing is left.
func TestFetchInto(t *testing.T) {
	bring := func(data []byte) func(whatsmeow.File) error {
		return func(f whatsmeow.File) error { _, err := f.Write(data); return err }
	}
	doc := &waE2E.Message{DocumentMessage: &waE2E.DocumentMessage{FileLength: proto.Uint64(10)}}
	photo := &waE2E.Message{ImageMessage: &waE2E.ImageMessage{}}
	for name, c := range map[string]struct {
		part *waE2E.Message
		data []byte
		ok   bool
	}{
		"a document":                   {doc, make([]byte, 10), true},
		"a document past what it says": {doc, make([]byte, 100<<10), false},
		"a photo":                      {photo, jpegOf(t, 300, 200), true},
		"a photo that isn't one":       {photo, []byte("<svg/>"), false},
	} {
		path := filepath.Join(t.TempDir(), "file")
		err := fetchInto(path, c.part, downloadable(c.part), bring(c.data))
		if (err == nil) != c.ok || !c.ok && !errors.Is(err, errRefused) {
			t.Errorf("%s: %v", name, err)
		}
		left, _ := os.ReadDir(filepath.Dir(path))
		if want := map[bool]int{true: 1, false: 0}[c.ok]; len(left) != want {
			t.Errorf("%s: %d files left, want %d", name, len(left), want)
		}
	}
}

func TestVideoInput(t *testing.T) {
	for data, want := range map[string]bool{
		"\x00\x00\x00\x18ftypmp42":           true,
		"\x1a\x45\xdf\xa3\x01\x00\x00\x00":   true,
		"#EXTM3U\nhttp://example.com/x.ts\n": false,
		"ffconcat version 1.0":               false,
		"":                                   false,
	} {
		path := filepath.Join(t.TempDir(), "v.mp4")
		os.WriteFile(path, []byte(data), 0o600)
		if _, ok := videoInput(path); ok != want {
			t.Errorf("%q: %v, want %v", data, ok, want)
		}
	}
}
