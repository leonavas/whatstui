package main

// Media kept to be downloaded later: what each message carries is stored
// with it, and `download` fetches it into the cache on demand.

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/binary"
	"errors"
	"io"
	"mime"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/proto/waMmsRetry"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
	"google.golang.org/protobuf/proto"
)

// Media is what the TUI shows of a file before it's downloaded.
type Media struct {
	// audio, image, video, document, sticker.
	Kind string `json:"kind"`
	Mime string `json:"mime,omitempty"`
	// A document's file name, as its sender wrote it.
	Name    string `json:"name,omitempty"`
	Seconds uint32 `json:"seconds,omitempty"`
	// A voice note, recorded in the app, rather than an audio file.
	PTT bool `json:"ptt,omitempty"`
	// A photo's or video's size, and a JPEG of it on disk to show until
	// (for a video, in place of) the file: the one its message carries, or
	// a frame of the video once that's here.
	Width  uint32 `json:"width,omitempty"`
	Height uint32 `json:"height,omitempty"`
	Thumb  string `json:"thumb,omitempty"`
	// A GIF: a video that loops, without sound.
	GIF bool `json:"gif,omitempty"`
	// The file, once it's in the cache.
	File string `json:"file,omitempty"`
}

var unavailable = tr("Media unavailable")

// mediaOf finds the downloadable part of a message: what it is, and a
// message with only that part, to keep for downloading it later.
func mediaOf(m *waE2E.Message) (*Media, *waE2E.Message) {
	// A business's card: the photo or video at its top.
	if c := cardOf(m); c != nil && c.header != nil {
		m = c.header
	}
	switch {
	case m.GetAudioMessage() != nil:
		x := m.GetAudioMessage()
		return &Media{Kind: "audio", Mime: x.GetMimetype(), Seconds: x.GetSeconds(), PTT: x.GetPTT()}, &waE2E.Message{AudioMessage: x}
	case m.GetImageMessage() != nil:
		x := m.GetImageMessage()
		return &Media{Kind: "image", Mime: x.GetMimetype()}, &waE2E.Message{ImageMessage: x}
	case m.GetVideoMessage() != nil:
		x := m.GetVideoMessage()
		return &Media{Kind: "video", Mime: x.GetMimetype(), Seconds: x.GetSeconds()}, &waE2E.Message{VideoMessage: x}
	case m.GetDocumentMessage() != nil:
		x := m.GetDocumentMessage()
		return &Media{Kind: "document", Mime: x.GetMimetype(), Name: documentName(x)}, &waE2E.Message{DocumentMessage: x}
	case m.GetStickerMessage() != nil:
		x := m.GetStickerMessage()
		return &Media{Kind: "sticker", Mime: x.GetMimetype()}, &waE2E.Message{StickerMessage: x}
	}
	return nil, nil
}

// documentName is what a document is called: its file name, else its title.
func documentName(x *waE2E.DocumentMessage) string {
	if n := x.GetFileName(); n != "" {
		return n
	}
	return x.GetTitle()
}

func partOf(blob []byte) *waE2E.Message {
	part := &waE2E.Message{}
	if blob == nil || proto.Unmarshal(blob, part) != nil {
		return nil
	}
	return part
}

// picture fills in what a photo's or video's bubble shows before it's
// downloaded; the thumbnail its message carries goes to disk once.
func (md *Media) picture(chat, id string, part *waE2E.Message) {
	path := mediaFile(chat, id, md.Mime)
	touch(path, path+".thumb.jpg", path+".frame.jpg")
	if st, err := os.Stat(path); err == nil && st.Size() > 0 {
		md.File = path
	}
	var thumb []byte
	switch {
	case part.GetImageMessage() != nil:
		x := part.GetImageMessage()
		md.Width, md.Height, thumb = x.GetWidth(), x.GetHeight(), x.GetJPEGThumbnail()
	case part.GetVideoMessage() != nil:
		x := part.GetVideoMessage()
		md.Width, md.Height, thumb, md.GIF = x.GetWidth(), x.GetHeight(), x.GetJPEGThumbnail(), x.GetGifPlayback()
		if _, err := os.Stat(path + ".frame.jpg"); err == nil {
			md.Thumb = path + ".frame.jpg"
			return
		}
	case part.GetStickerMessage() != nil:
		// Its file is small: fetched as it shows, no thumbnail needed.
		x := part.GetStickerMessage()
		md.Width, md.Height = x.GetWidth(), x.GetHeight()
		return
	case part.GetDocumentMessage() != nil:
		md.Name = documentName(part.GetDocumentMessage())
		return
	default:
		return
	}
	if t := path + ".thumb.jpg"; saveThumb(t, thumb) {
		md.Thumb = t
	}
}

// One poster at a time, and not again for a video it failed on.
var (
	posterMu     sync.Mutex
	posterFailed sync.Map
)

// poster puts a sharper picture of a downloaded video in its bubble than
// the small one its message carries: a frame, through ffmpeg when it's there.
func poster(chat, id, path string) {
	posterMu.Lock()
	defer posterMu.Unlock()
	out := path + ".frame.jpg"
	if _, err := os.Stat(out); err == nil {
		return
	}
	if _, failed := posterFailed.Load(out); failed {
		return
	}
	in, ok := videoInput(path)
	if !ok {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	tmp := out + ".tmp"
	args := append([]string{"-v", "error", "-nostdin", "-y", "-max_pixels", strconv.Itoa(maxPixels)}, in...)
	err := exec.CommandContext(ctx, "ffmpeg", append(args, "-vf", "scale='min(720,iw)':-2,thumbnail=30",
		"-frames:v", "1", "-f", "mjpeg", tmp)...).Run()
	if err != nil || os.Rename(tmp, out) != nil {
		os.Remove(tmp)
		posterFailed.Store(out, true)
		return
	}
	emit(map[string]any{"t": "thumb", "chat": chat, "id": id, "path": out})
}

// videoInput is ffmpeg's input for a video kept to one self-contained
// file: MP4/QuickTime (ftyp) or Matroska/WebM (EBML) from its first bytes,
// read only by those demuxers and only through the file protocol.
// Playlists, concat lists and the like would open other files or URLs.
// False for any other container.
func videoInput(path string) ([]string, bool) {
	f, err := os.Open(path)
	if err != nil {
		return nil, false
	}
	defer f.Close()
	head := make([]byte, 8)
	if _, err := io.ReadFull(f, head); err != nil {
		return nil, false
	}
	if string(head[4:8]) != "ftyp" && !bytes.Equal(head[:4], []byte{0x1a, 0x45, 0xdf, 0xa3}) {
		return nil, false
	}
	return []string{"-protocol_whitelist", "file", "-format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm", "-i", "file:" + path}, true
}

func downloadable(m *waE2E.Message) whatsmeow.DownloadableMessage {
	switch {
	case m.GetAudioMessage() != nil:
		return m.GetAudioMessage()
	case m.GetImageMessage() != nil:
		return m.GetImageMessage()
	case m.GetVideoMessage() != nil:
		return m.GetVideoMessage()
	case m.GetDocumentMessage() != nil:
		return m.GetDocumentMessage()
	case m.GetStickerMessage() != nil:
		return m.GetStickerMessage()
	}
	return nil
}

func setDirectPath(m *waE2E.Message, p string) {
	switch {
	case m.GetAudioMessage() != nil:
		m.AudioMessage.DirectPath = &p
	case m.GetImageMessage() != nil:
		m.ImageMessage.DirectPath = &p
	case m.GetVideoMessage() != nil:
		m.VideoMessage.DirectPath = &p
	case m.GetDocumentMessage() != nil:
		m.DocumentMessage.DirectPath = &p
	case m.GetStickerMessage() != nil:
		m.StickerMessage.DirectPath = &p
	}
}

// storeMedia keeps what a message's media is; a nil part keeps the keys
// stored before (a pending message rewritten).
func (b *Bridge) storeMedia(chat, id string, md *Media, part *waE2E.Message, waChat, waSender string) {
	if md == nil {
		return
	}
	var blob []byte
	if part != nil {
		// Without its context: what it replied to isn't kept twice.
		bare := proto.Clone(part).(*waE2E.Message)
		setContext(bare, nil)
		blob, _ = proto.Marshal(bare)
	}
	defer func() {
		if part != nil && takeRecovery(chat, id) {
			logf("recover %s %s: media arrived", chat, id)
			go func() {
				// Its bubble learns whether it's a voice note, then it plays.
				if m := b.load(chat, id); m != nil {
					emit(map[string]any{"t": "message", "msg": m})
				}
				b.download(chat, id, false)
			}()
		}
	}()
	_, err := b.db.Exec(`INSERT INTO media (chat, id, kind, mime, seconds, ptt, proto, wa_chat, wa_sender) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT (chat, id) DO UPDATE SET kind = excluded.kind, mime = excluded.mime,
			seconds = max(seconds, excluded.seconds), ptt = excluded.ptt, proto = COALESCE(excluded.proto, proto),
			wa_chat = excluded.wa_chat, wa_sender = excluded.wa_sender`,
		chat, id, md.Kind, md.Mime, md.Seconds, md.PTT, blob, waChat, waSender)
	if err != nil {
		logf("store media %s: %v", id, err)
	}
}

var exts = map[string]string{
	"audio/ogg": "ogg", "audio/mpeg": "mp3", "audio/mp4": "m4a", "audio/x-m4a": "m4a", "audio/aac": "aac", "audio/amr": "amr",
	"image/jpeg": "jpg", "image/png": "png", "image/webp": "webp", "video/mp4": "mp4", "video/3gpp": "3gp", "application/pdf": "pdf",
	// Documents, whatever the system's mime types say.
	"text/plain": "txt", "text/csv": "csv", "text/markdown": "md", "application/rtf": "rtf", "application/epub+zip": "epub",
	"application/msword": "doc", "application/vnd.ms-excel": "xls", "application/vnd.ms-powerpoint": "ppt",
	"application/vnd.openxmlformats-officedocument.wordprocessingml.document":   "docx",
	"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet":         "xlsx",
	"application/vnd.openxmlformats-officedocument.presentationml.presentation": "pptx",
	"application/vnd.oasis.opendocument.text":                                   "odt", "application/vnd.oasis.opendocument.spreadsheet": "ods",
	"application/vnd.oasis.opendocument.presentation": "odp",
	"application/zip": "zip", "application/x-zip-compressed": "zip", "application/vnd.rar": "rar", "application/x-rar-compressed": "rar",
	"application/x-7z-compressed": "7z", "image/gif": "gif", "image/heic": "heic", "video/quicktime": "mov", "video/webm": "webm",
}

// extOf is the extension a media's file gets from the type its sender
// declared: letters and digits only, so it never makes a path of its own.
func extOf(mimeType string) string {
	t, _, _ := mime.ParseMediaType(mimeType)
	if e, ok := exts[t]; ok {
		return e
	}
	if es, _ := mime.ExtensionsByType(t); len(es) > 0 {
		if e := strings.TrimPrefix(es[0], "."); e != "" && len(e) <= 8 && strings.IndexFunc(e, func(r rune) bool {
			return !(r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9')
		}) < 0 {
			return e
		}
	}
	return "bin"
}

// mediaDir is where the media goes: ~/.cache/whatstui/media.
func mediaDir() string {
	dir, err := os.UserCacheDir()
	if err != nil {
		dir = os.TempDir()
	}
	return filepath.Join(dir, "whatstui", "media")
}

// mediaFile is where a message's media goes: <mediaDir>/<chat>_<id>.<ext>.
func mediaFile(chat, id, mimeType string) string {
	return filepath.Join(mediaDir(), fileKey(chat+"_"+id)+"."+extOf(mimeType))
}

func fileKey(s string) string {
	return strings.NewReplacer("@", "_", ".", "_", ":", "_", "/", "_").Replace(s)
}

// Media and profile pictures not seen in this long leave the disk: the keys
// stay in the database, so they're fetched again when they're wanted.
const keepUnseen = 7 * 24 * time.Hour

// touch marks files as just seen: their mtime is when they last showed.
// Missing ones are left alone.
func touch(paths ...string) {
	now := time.Now()
	for _, p := range paths {
		os.Chtimes(p, now, now)
	}
}

// The cache folder kept under this. Media seen in the last keepSeen stays
// even over it: it may be on screen or playing.
const (
	cacheBudget = 900 << 20
	keepSeen    = time.Hour
)

// sweep removes, at start and once an hour, the media not seen and the
// profile pictures not asked for (fetched at most daily) in keepUnseen,
// then trims the cache to cacheBudget.
func (b *Bridge) sweep() {
	for {
		for _, dir := range []string{mediaDir(), filepath.Join(b.dir, "avatars")} {
			entries, _ := os.ReadDir(dir)
			for _, e := range entries {
				if info, err := e.Info(); err == nil && !e.IsDir() && time.Since(info.ModTime()) > keepUnseen {
					os.Remove(filepath.Join(dir, e.Name()))
				}
			}
		}
		trimCache()
		time.Sleep(time.Hour)
	}
}

// trimCache brings the cache folder (~/.cache/whatstui) under
// cacheBudget, the media least recently seen going first.
func trimCache() {
	root := filepath.Dir(mediaDir())
	total := dirSize(root)
	if total <= cacheBudget {
		return
	}
	type file struct {
		path string
		size int64
		seen time.Time
	}
	var files []file
	entries, _ := os.ReadDir(mediaDir())
	for _, e := range entries {
		if info, err := e.Info(); err == nil && info.Mode().IsRegular() && !strings.HasSuffix(e.Name(), ".tmp") {
			files = append(files, file{filepath.Join(mediaDir(), e.Name()), info.Size(), info.ModTime()})
		}
	}
	slices.SortFunc(files, func(a, b file) int { return a.seen.Compare(b.seen) })
	var freed int64
	for _, f := range files {
		if total <= cacheBudget || time.Since(f.seen) < keepSeen {
			break
		}
		if os.Remove(f.path) == nil {
			total -= f.size
			freed += f.size
		}
	}
	if freed > 0 {
		logf("cache over budget: %d MB of media removed, %d MB left", freed>>20, total>>20)
	}
}

// dirSize is what the regular files under dir take, in bytes.
func dirSize(dir string) int64 {
	var n int64
	filepath.WalkDir(dir, func(_ string, d os.DirEntry, err error) error {
		if err == nil && d.Type().IsRegular() {
			if info, err := d.Info(); err == nil {
				n += info.Size()
			}
		}
		return nil
	})
	return n
}

// writeFile writes a picture the TUI will show: a PNG without its text
// and color-profile chunks (see pngSafe).
func writeFile(path string, data []byte) error {
	return writeRaw(path, pngSafe(data))
}

// pngSafe drops a PNG's tEXt, zTXt, iTXt and iCCP chunks: compressed, a few
// kilobytes of them can grow to gigabytes in a decoder, and the pictures
// come from anyone. What isn't a PNG is left as it is.
func pngSafe(data []byte) []byte {
	sig := []byte("\x89PNG\r\n\x1a\n")
	if !bytes.HasPrefix(data, sig) {
		return data
	}
	out := append(make([]byte, 0, len(data)), sig...)
	for p := len(sig); p+12 <= len(data); {
		end := p + 12 + int(binary.BigEndian.Uint32(data[p:]))
		if end > len(data) {
			break
		}
		kind := string(data[p+4 : p+8])
		switch kind {
		case "tEXt", "zTXt", "iTXt", "iCCP":
		default:
			out = append(out, data[p:end]...)
		}
		if kind == "IEND" {
			break
		}
		p = end
	}
	return out
}

func writeRaw(path string, data []byte) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

// linkOrCopy: a hard link when it's the same disk, a copy when not.
func linkOrCopy(from, to string) error {
	if err := os.MkdirAll(filepath.Dir(to), 0o700); err != nil {
		return err
	}
	os.Remove(to)
	if os.Link(from, to) == nil {
		return nil
	}
	in, err := os.Open(from)
	if err != nil {
		return err
	}
	defer in.Close()
	tmp := to + ".tmp"
	out, err := os.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o600)
	if err != nil {
		return err
	}
	if _, err := io.Copy(out, in); err != nil {
		out.Close()
		return err
	}
	out.Close()
	return os.Rename(tmp, to)
}

// A media the phone was asked to upload again, waiting for its answer.
type reupload struct {
	chat, id, path string
	part           *waE2E.Message
}

var (
	flightMu sync.Mutex
	// The downloads going on, by chat and id: true once someone waits for
	// the answer, which an `auto` one may not give.
	flights   = map[string]bool{}
	reMu      sync.Mutex
	reuploads = map[types.MessageID]reupload{}
	// Messages whose media's keys were asked of the phone, by chat and id.
	recovering = map[string]bool{}
)

func mediaDone(chat, id, path string) {
	emit(map[string]any{"t": "media", "chat": chat, "id": id, "path": path})
}

func mediaFailed(chat, id, why string) {
	emit(map[string]any{"t": "media", "chat": chat, "id": id, "error": why})
}

// download fetches a message's media into the cache, once; the answer is a
// `media` event with the file, or with why not. An `auto` one (a photo
// on screen) gives up quietly where the phone would have to be asked.
func (b *Bridge) download(chat, id string, auto bool) {
	key := chat + "\x00" + id
	if !takeOff(key, auto) {
		return
	}
	b.downloadNow(chat, id, auto)
	// Asked for during an `auto` one, which may have failed quietly.
	if land(key) && auto {
		b.download(chat, id, false)
	}
}

// takeOff starts a download, unless it's already going on: then one that
// isn't `auto` is noted, for `land` to tell.
func takeOff(key string, auto bool) bool {
	flightMu.Lock()
	defer flightMu.Unlock()
	asked, busy := flights[key]
	flights[key] = asked || !auto
	return !busy
}

// land ends a download, and says whether someone waits for its answer.
func land(key string) bool {
	flightMu.Lock()
	defer flightMu.Unlock()
	asked := flights[key]
	delete(flights, key)
	return asked
}

func (b *Bridge) downloadNow(chat, id string, auto bool) {
	var mimeType, kind, waChat, waSender, sender string
	var blob []byte
	var fromMe bool
	var ts int64
	err := b.db.QueryRow(`SELECT COALESCE(mime, ''), COALESCE(media.kind, ''), proto, COALESCE(media.wa_chat, ''), COALESCE(media.wa_sender, ''), sender, from_me, ts
		FROM messages LEFT JOIN media USING (chat, id) WHERE chat = ? AND id = ?`, chat, id).
		Scan(&mimeType, &kind, &blob, &waChat, &waSender, &sender, &fromMe, &ts)
	if err != nil {
		if !auto {
			logf("download %s %s: not stored: %v", chat, id, err)
			mediaFailed(chat, id, unavailable)
		} else if !errors.Is(err, sql.ErrNoRows) {
			logf("download %s %s (auto): %v", chat, id, err)
		}
		return
	}
	path := mediaFile(chat, id, mimeType)
	done := func() {
		mediaDone(chat, id, path)
		if kind == "video" {
			poster(chat, id, path)
		}
	}
	if st, err := os.Stat(path); mimeType != "" && err == nil && st.Size() > 0 {
		touch(path, path+".frame.jpg")
		done()
		return
	}
	part := &waE2E.Message{}
	if blob == nil || proto.Unmarshal(blob, part) != nil || downloadable(part) == nil {
		// Stored before the keys were kept: the phone has them.
		if !auto {
			b.recoverMedia(chat, id, sender, ts)
		}
		return
	}
	err = b.fetch(chat, part, path)
	switch {
	case err == nil:
		if !b.stillHere(chat, id) {
			os.Remove(path)
			return
		}
		done()
	case auto:
		logf("download %s (auto): %v", id, err)
	case errors.Is(err, whatsmeow.ErrMediaDownloadFailedWith404) || errors.Is(err, whatsmeow.ErrMediaDownloadFailedWith410):
		// Expired on the server: the phone, if it still has it, uploads it again.
		logf("download %s %s: expired (%v), asking the phone", chat, id, err)
		if b.askReupload(chat, id, path, part, waChat, waSender, fromMe) != nil {
			mediaFailed(chat, id, unavailable)
		}
	default:
		logf("download %s: %v", id, err)
		mediaFailed(chat, id, unavailable)
	}
}

// Media downloads, three at a time: photos on screen ask for theirs as
// they scroll by. Media refused once (too large, not what it says it is)
// isn't fetched again until the bridge restarts.
var (
	fetchSem = make(chan struct{}, 3)
	rejected sync.Map
)

func (b *Bridge) fetch(chat string, part *waE2E.Message, path string) error {
	if _, bad := rejected.Load(path); bad {
		return errRefused
	}
	dl := downloadable(part)
	if dl == nil {
		return errors.New("missing media")
	}
	fetchSem <- struct{}{}
	defer func() { <-fetchSem }()
	ctx, cancel := context.WithTimeout(b.ctx, 2*time.Minute)
	defer cancel()
	get := func(f whatsmeow.File) error { return b.cli.DownloadToFile(ctx, dl, f) }
	// WhatsApp's own announcements (the official account) carry no path,
	// only a public static URL, still encrypted with the message's key.
	if st, ok := dl.(interface{ GetStaticURL() string }); ok && dl.GetDirectPath() == "" && st.GetStaticURL() != "" {
		u, err := url.Parse(st.GetStaticURL())
		if err != nil || !officialMediaURL(u) || chat != types.PSAJID.String() {
			return errors.New("untrusted static media source")
		}
		ctx = context.WithValue(ctx, officialMedia{}, true)
		get = func(f whatsmeow.File) error {
			data, err := b.cli.DangerousInternals().DownloadAndDecrypt(ctx, st.GetStaticURL(), dl.GetMediaKey(), whatsmeow.GetMediaType(dl), dl.GetFileEncSHA256(), dl.GetFileSHA256())
			if err == nil {
				_, err = f.Write(data)
			}
			return err
		}
	}
	err := fetchInto(path, part, dl, get)
	if errors.Is(err, errRefused) {
		rejected.Store(path, true)
	}
	return err
}

// fetchInto leaves what get brings at path, whole or not at all: a picture
// within its rule, the rest as sent, up to the size its message says.
func fetchInto(path string, part *waE2E.Message, dl whatsmeow.DownloadableMessage, get func(whatsmeow.File) error) error {
	if r, ok := pictureRuleOf(part); ok {
		data, err := fetchPicture(path, r, get)
		if err != nil {
			return err
		}
		return writeFile(path, data)
	}
	f, err := createTemp(path)
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	defer f.Close()
	if err = get(&cappedFile{f: f, max: mediaCap(part, dl)}); err != nil {
		return err
	}
	if err = f.Close(); err != nil {
		return err
	}
	return os.Rename(f.Name(), path)
}

// mediaCap is the most bytes a download may bring: the size its message
// says, plus encryption's padding and MAC; WhatsApp's 2 GB when it says
// none, and less for audio, whose bubble shows a length, not a size.
func mediaCap(part *waE2E.Message, dl whatsmeow.DownloadableMessage) int64 {
	const most = 2 << 30
	n := int64(most)
	if l, ok := dl.(interface{ GetFileLength() uint64 }); ok && l.GetFileLength() > 0 && l.GetFileLength() < most {
		n = int64(l.GetFileLength()) + 64<<10
	}
	if a := part.GetAudioMessage(); a != nil {
		n = min(n, 256<<20)
		if a.GetPTT() {
			n = min(n, 64<<20)
		}
	}
	return n
}

// stillHere is false for a message that left (disappeared, was deleted)
// while its media came.
func (b *Bridge) stillHere(chat, id string) bool {
	var one int
	return b.db.QueryRow(`SELECT 1 FROM messages WHERE chat = ? AND id = ?`, chat, id).Scan(&one) == nil
}

func (b *Bridge) askReupload(chat, id, path string, part *waE2E.Message, waChat, waSender string, fromMe bool) error {
	c, err := types.ParseJID(waChat)
	if err != nil {
		return err
	}
	s, _ := types.ParseJID(waSender)
	info := &types.MessageInfo{
		MessageSource: types.MessageSource{Chat: c, Sender: s, IsFromMe: fromMe, IsGroup: c.Server == types.GroupServer},
		ID:            id,
	}
	if err := b.cli.SendMediaRetryReceipt(b.ctx, info, downloadable(part).GetMediaKey()); err != nil {
		logf("media retry %s: %v", id, err)
		return err
	}
	reMu.Lock()
	reuploads[id] = reupload{chat, id, path, part}
	reMu.Unlock()
	// The phone may be off, or no longer have it.
	time.AfterFunc(30*time.Second, func() {
		if _, ok := takeReupload(id); ok {
			logf("media retry %s: no answer from the phone", id)
			mediaFailed(chat, id, unavailable)
		}
	})
	return nil
}

func takeReupload(id types.MessageID) (reupload, bool) {
	reMu.Lock()
	defer reMu.Unlock()
	r, ok := reuploads[id]
	delete(reuploads, id)
	return r, ok
}

// mediaRetry is the phone's answer: the media's new path, or that it's gone.
func (b *Bridge) mediaRetry(e *events.MediaRetry) {
	r, ok := takeReupload(e.MessageID)
	if !ok {
		return
	}
	n, err := whatsmeow.DecryptMediaRetryNotification(e, downloadable(r.part).GetMediaKey())
	if err != nil || n.GetResult() != waMmsRetry.MediaRetryNotification_SUCCESS || n.GetDirectPath() == "" {
		logf("media retry %s: %v, result %v", r.id, err, n.GetResult())
		mediaFailed(r.chat, r.id, unavailable)
		return
	}
	setDirectPath(r.part, n.GetDirectPath())
	if blob, err := proto.Marshal(r.part); err == nil {
		b.db.Exec(`UPDATE media SET proto = ? WHERE chat = ? AND id = ?`, blob, r.chat, r.id)
	}
	if err := b.fetch(r.chat, r.part, r.path); err != nil {
		logf("download %s after retry: %v", r.id, err)
		mediaFailed(r.chat, r.id, unavailable)
		return
	}
	mediaDone(r.chat, r.id, r.path)
	if r.part.GetVideoMessage() != nil {
		poster(r.chat, r.id, r.path)
	}
}

func takeRecovery(chat, id string) bool {
	reMu.Lock()
	defer reMu.Unlock()
	ok := recovering[chat+"\x00"+id]
	delete(recovering, chat+"\x00"+id)
	return ok
}

// recoverMedia asks the phone again for a message stored without its
// media's keys, two ways: the message itself by its key (the request
// WhatsApp uses for messages a device couldn't decrypt), and an on-demand
// history sync around it. Whichever answers first stores the keys, and
// storeMedia carries on into the download.
func (b *Bridge) recoverMedia(chat, id, sender string, ts int64) {
	key := chat + "\x00" + id
	reMu.Lock()
	busy := recovering[key]
	recovering[key] = true
	reMu.Unlock()
	if busy {
		return
	}
	time.AfterFunc(20*time.Second, func() {
		if takeRecovery(chat, id) {
			logf("recover %s %s: no answer from the phone", chat, id)
			mediaFailed(chat, id, unavailable)
		}
	})
	jid, err := types.ParseJID(chat)
	if err != nil {
		return
	}
	// The phone may know a 1:1 chat by its LID: ask under both.
	chats := []types.JID{jid}
	if jid.Server == types.DefaultUserServer && b.stored() {
		if lid, err := b.cli.Store.LIDs.GetLIDForPN(b.ctx, jid); err == nil && !lid.IsEmpty() {
			chats = append(chats, lid)
		}
	}
	from, _ := types.ParseJID(sender)

	// A history request returns the messages before its anchor: the next
	// one we have, or, for the newest, one that doesn't exist, from now.
	anchor := types.MessageInfo{ID: b.cli.GenerateMessageID(), Timestamp: time.Now()}
	anchor.IsFromMe = true
	var aID string
	var aFromMe bool
	var aTS int64
	if b.db.QueryRow(`SELECT id, from_me, ts FROM messages WHERE chat = ? AND (ts > ? OR (ts = ? AND id > ?)) ORDER BY ts, id LIMIT 1`,
		chat, ts, ts, id).Scan(&aID, &aFromMe, &aTS) == nil {
		anchor = types.MessageInfo{ID: aID, Timestamp: time.Unix(aTS, 0)}
		anchor.IsFromMe = aFromMe
	}
	for _, c := range chats {
		_, err := b.cli.SendPeerMessage(b.ctx, b.cli.BuildUnavailableMessageRequest(c, from, id))
		logf("recover %s: asked the phone for message %s (sender %s): err=%v", c, id, from, err)
		a := anchor
		a.Chat = c
		_, err = b.cli.SendPeerMessage(b.ctx, b.cli.BuildHistorySyncRequest(&a, 10))
		logf("recover %s: asked for 10 messages before %s (ts %d, from me %v, real %v): err=%v", c, a.ID, a.Timestamp.Unix(), a.IsFromMe, aID != "", err)
	}
}
