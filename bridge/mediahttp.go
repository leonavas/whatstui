package main

import (
	"context"
	"errors"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"strings"
	"time"
)

// officialMedia marks the requests for the official account's static media.
type officialMedia struct{}

func officialMediaURL(u *url.URL) bool {
	return u != nil && u.Scheme == "https" && u.User == nil && u.Opaque == "" &&
		strings.EqualFold(u.Hostname(), "static.whatsapp.net") && (u.Port() == "" || u.Port() == "443")
}

// The official account's static media goes only to WhatsApp's host, on a
// public address, redirects too: the URL comes in a message.
type mediaTransport struct {
	normal, official *http.Transport
}

func (t mediaTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	if r.Context().Value(officialMedia{}) != nil {
		if !officialMediaURL(r.URL) {
			return nil, errors.New("untrusted static media destination")
		}
		return t.official.RoundTrip(r)
	}
	return t.normal.RoundTrip(r)
}

func mediaHTTPClient() *http.Client {
	normal := http.DefaultTransport.(*http.Transport).Clone()
	official := normal.Clone()
	official.Proxy = nil
	official.DialContext = func(ctx context.Context, network, address string) (net.Conn, error) {
		host, port, err := net.SplitHostPort(address)
		if err != nil || !strings.EqualFold(host, "static.whatsapp.net") || port != "443" {
			return nil, errors.New("untrusted static media address")
		}
		ips, err := net.DefaultResolver.LookupNetIP(ctx, "ip", host)
		if err != nil {
			return nil, err
		}
		dialer := net.Dialer{Timeout: 10 * time.Second}
		for _, ip := range ips {
			ip = ip.Unmap()
			if !ip.IsGlobalUnicast() || ip.IsPrivate() || ip.IsLoopback() ||
				netip.MustParsePrefix("100.64.0.0/10").Contains(ip) || netip.MustParsePrefix("198.18.0.0/15").Contains(ip) {
				continue
			}
			if conn, err := dialer.DialContext(ctx, network, net.JoinHostPort(ip.String(), port)); err == nil {
				return conn, nil
			}
		}
		return nil, errors.New("no reachable public static media address")
	}
	return &http.Client{
		Transport: mediaTransport{normal: normal, official: official},
		CheckRedirect: func(r *http.Request, via []*http.Request) error {
			if len(via) >= 10 || (r.Context().Value(officialMedia{}) != nil && !officialMediaURL(r.URL)) {
				return errors.New("media redirect refused")
			}
			return nil
		},
	}
}
