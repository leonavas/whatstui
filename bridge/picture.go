package main

// Pictures from WhatsApp that the TUI decodes (thumbnails, photos, stickers,
// profile pictures) are bounded before it sees them: their bytes, and the
// size their header says. A download comes through a file, never whole in
// memory.

import (
	"bytes"
	"encoding/binary"
	"errors"
	"image"
	"image/color"
	"io"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/proto/waE2E"
)

// A pictureRule bounds one kind of picture: its bytes, its pixels (from
// its header, before anything decodes it) and its formats.
type pictureRule struct {
	maxLen  int64
	pixels  int64
	formats string
}

// maxPixels is more than any photo WhatsApp sends.
const maxPixels = 4096 * 4096

var (
	thumbRule   = pictureRule{maxLen: 2 << 20, pixels: 1600 * 1600, formats: "jpeg"}
	photoRule   = pictureRule{maxLen: 32 << 20, pixels: maxPixels, formats: "jpeg png gif webp"}
	stickerRule = pictureRule{maxLen: 4 << 20, pixels: 1024 * 1024, formats: "webp"}
	avatarRule  = pictureRule{maxLen: maxPicture, pixels: maxPixels, formats: "jpeg"}
)

func (r pictureRule) fits(cfg image.Config, format string) bool {
	return cfg.Width > 0 && cfg.Height > 0 && int64(cfg.Width)*int64(cfg.Height) <= r.pixels &&
		slices.Contains(strings.Fields(r.formats), format)
}

// ok checks a whole picture against the rule.
func (r pictureRule) ok(data []byte) bool {
	if len(data) == 0 || int64(len(data)) > r.maxLen {
		return false
	}
	cfg, format, err := image.DecodeConfig(bytes.NewReader(data))
	return err == nil && r.fits(cfg, format)
}

// saveThumb leaves a thumbnail at path for the TUI, the one there or data;
// false when data doesn't keep to thumbRule.
func saveThumb(path string, data []byte) bool {
	if _, err := os.Stat(path); err == nil {
		return true
	}
	return thumbRule.ok(data) && writeFile(path, data) == nil
}

// fetchPicture brings a picture through a temp file next to path, which
// get may fill with at most the rule's bytes, and reads it only if its
// header keeps to the rule.
func fetchPicture(path string, r pictureRule, get func(whatsmeow.File) error) ([]byte, error) {
	f, err := createTemp(path)
	if err != nil {
		return nil, err
	}
	defer os.Remove(f.Name())
	defer f.Close()
	if err = get(&cappedFile{f: f, max: r.maxLen}); err != nil {
		return nil, err
	}
	if _, err = f.Seek(0, io.SeekStart); err != nil {
		return nil, err
	}
	cfg, format, err := image.DecodeConfig(f)
	if err != nil || !r.fits(cfg, format) {
		return nil, errRefused
	}
	if _, err = f.Seek(0, io.SeekStart); err != nil {
		return nil, err
	}
	return io.ReadAll(io.LimitReader(f, r.maxLen))
}

var errRefused = errors.New("media too large or not what it says it is")

// createTemp opens a new, private temp file next to path.
func createTemp(path string) (*os.File, error) {
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return nil, err
	}
	return os.CreateTemp(filepath.Dir(path), filepath.Base(path)+".*.dl")
}

// pictureRuleOf is the rule for a message's media when the TUI draws it
// as a picture; false for what it doesn't (videos, audio, documents).
func pictureRuleOf(part *waE2E.Message) (pictureRule, bool) {
	switch {
	case part.GetStickerMessage() != nil:
		return stickerRule, true
	case part.GetImageMessage() != nil:
		return photoRule, true
	}
	return pictureRule{}, false
}

// cappedFile is a whatsmeow.File that refuses to grow past max bytes. It
// wraps rather than embeds *os.File, whose ReadFrom would let io.Copy
// write around the cap.
type cappedFile struct {
	f   *os.File
	max int64
}

func (c *cappedFile) Read(p []byte) (int, error)              { return c.f.Read(p) }
func (c *cappedFile) ReadAt(p []byte, off int64) (int, error) { return c.f.ReadAt(p, off) }
func (c *cappedFile) Seek(off int64, whence int) (int64, error) {
	return c.f.Seek(off, whence)
}
func (c *cappedFile) Stat() (os.FileInfo, error) { return c.f.Stat() }
func (c *cappedFile) Truncate(size int64) error {
	if size > c.max {
		return errRefused
	}
	return c.f.Truncate(size)
}
func (c *cappedFile) Write(p []byte) (int, error) {
	off, err := c.f.Seek(0, io.SeekCurrent)
	if err != nil {
		return 0, err
	}
	if off+int64(len(p)) > c.max {
		return 0, errRefused
	}
	return c.f.Write(p)
}
func (c *cappedFile) WriteAt(p []byte, off int64) (int, error) {
	if off+int64(len(p)) > c.max {
		return 0, errRefused
	}
	return c.f.WriteAt(p, off)
}

// WebP's size, from its header, for image.DecodeConfig; it isn't decoded
// here.
func init() {
	image.RegisterFormat("webp", "RIFF????WEBP", decodeWebP, webpConfig)
}

var errWebP = errors.New("webp: not decoded here")

func decodeWebP(io.Reader) (image.Image, error) { return nil, errWebP }

func webpConfig(r io.Reader) (image.Config, error) {
	var h [30]byte
	n, err := io.ReadFull(r, h[:])
	if err != nil && !errors.Is(err, io.ErrUnexpectedEOF) {
		return image.Config{}, err
	}
	cfg := image.Config{ColorModel: color.NRGBAModel}
	switch string(h[12:16]) {
	case "VP8X":
		if n >= 30 {
			cfg.Width = 1 + (int(h[24]) | int(h[25])<<8 | int(h[26])<<16)
			cfg.Height = 1 + (int(h[27]) | int(h[28])<<8 | int(h[29])<<16)
			return cfg, nil
		}
	case "VP8 ":
		if n >= 30 && h[23] == 0x9d && h[24] == 0x01 && h[25] == 0x2a {
			cfg.Width = int(binary.LittleEndian.Uint16(h[26:]) & 0x3fff)
			cfg.Height = int(binary.LittleEndian.Uint16(h[28:]) & 0x3fff)
			return cfg, nil
		}
	case "VP8L":
		if n >= 25 && h[20] == 0x2f {
			bits := binary.LittleEndian.Uint32(h[21:])
			cfg.Width = 1 + int(bits&0x3fff)
			cfg.Height = 1 + int(bits>>14&0x3fff)
			return cfg, nil
		}
	}
	return image.Config{}, errors.New("webp: bad header")
}
