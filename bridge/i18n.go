package main

import (
	"embed"
	"os"
	"strings"
)

// The interface's language, as whatstui passes it in WHATSTUI_LANG. Every
// text the user sees goes through tr. Dictionaries live in bridge/locales,
// one <code>.tsv file each; adding a language is just adding a file.
//
//go:embed locales/*.tsv
var localeFS embed.FS

type lang struct {
	code  string
	texts map[string]string
}

var (
	langs       = loadLangs()
	currentLang = pickLang(os.Getenv("WHATSTUI_LANG"))
)

func loadLangs() []lang {
	entries, err := localeFS.ReadDir("locales")
	if err != nil {
		return nil
	}
	out := make([]lang, 0, len(entries))
	var en lang
	for _, e := range entries {
		name := e.Name()
		if e.IsDir() || !strings.HasSuffix(name, ".tsv") {
			continue
		}
		b, err := localeFS.ReadFile("locales/" + name)
		if err != nil {
			continue
		}
		l := lang{code: strings.TrimSuffix(name, ".tsv"), texts: parseTSV(string(b))}
		if l.code == "en" {
			en = l
		} else {
			out = append(out, l)
		}
	}
	// English first: it's the fallback.
	if en.code != "" {
		out = append([]lang{en}, out...)
	}
	return out
}

func parseTSV(body string) map[string]string {
	out := map[string]string{}
	for _, line := range strings.Split(body, "\n") {
		line = strings.TrimSuffix(line, "\r")
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		k, v, ok := strings.Cut(line, "\t")
		if !ok || k == "" {
			continue
		}
		out[k] = v
	}
	return out
}

func pickLang(code string) *lang {
	if len(langs) == 0 {
		return &lang{texts: map[string]string{}}
	}
	norm := strings.ToLower(strings.ReplaceAll(strings.TrimSpace(code), "_", "-"))
	if norm != "" {
		for i := range langs {
			if strings.ToLower(langs[i].code) == norm {
				return &langs[i]
			}
		}
		short := strings.SplitN(norm, "-", 2)[0]
		for i := range langs {
			lc := strings.ToLower(langs[i].code)
			if lc == short || strings.SplitN(lc, "-", 2)[0] == short {
				return &langs[i]
			}
		}
	}
	// Default to English, or the first dictionary.
	for i := range langs {
		if langs[i].code == "en" {
			return &langs[i]
		}
	}
	return &langs[0]
}

// tr returns the translation for key in the chosen language, falling back to
// English and then to the key itself.
func tr(key string) string {
	if v, ok := currentLang.texts[key]; ok {
		return v
	}
	for i := range langs {
		if langs[i].code == "en" {
			if v, ok := langs[i].texts[key]; ok {
				return v
			}
			break
		}
	}
	return key
}

// trAll returns the translation of key in every dictionary, for recognising
// texts written by an earlier run in another language.
func trAll(key string) []string {
	out := make([]string, 0, len(langs))
	for _, l := range langs {
		if v, ok := l.texts[key]; ok && v != "" {
			out = append(out, v)
		}
	}
	return out
}
