package main

// The app state (pins, archives, mutes, read marks, favorites, names) is a
// chain of patches checked against a hash. Once this copy strays from the
// phone's, every later patch fails, ours too: it's read again in full, and
// when that copy is bad as well, asked of the phone.

import (
	"context"
	"errors"
	"sync"
	"time"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/appstate"
	"go.mau.fi/whatsmeow/types/events"
)

type stateRepair struct {
	mu   sync.Mutex
	done map[appstate.WAPatchName]repaired
	// When the phone was last asked for its copy of each.
	asked map[appstate.WAPatchName]time.Time
	askMu sync.Mutex
}

type repaired struct {
	at  time.Time
	err error
}

const (
	// One repair answers for everything that failed around it.
	repairFor = time.Minute
	askEvery  = time.Hour
)

var errRepairing = errors.New(tr("out of sync with your phone; asked it for a new copy, try again in a moment"))

// brokenState tells a copy that strayed from a failure that may pass (no
// connection, a key still to come).
func brokenState(err error) bool {
	for _, e := range []error{
		appstate.ErrMismatchingLTHash, appstate.ErrMismatchingPatchMAC, appstate.ErrMismatchingContentMAC,
		appstate.ErrMismatchingIndexMAC, appstate.ErrMissingPreviousSetValueOperation,
	} {
		if errors.Is(err, e) {
			return true
		}
	}
	return false
}

// sendAppState sends a patch, once more after a repair when the copy it was
// made on turns out broken.
func (b *Bridge) sendAppState(ctx context.Context, patch appstate.PatchInfo) error {
	err := b.cli.SendAppState(ctx, patch)
	if !brokenState(err) {
		return err
	}
	logf("app state %s: %v", patch.Type, err)
	if err := b.repairState(patch.Type); err != nil {
		return err
	}
	return b.cli.SendAppState(ctx, patch)
}

// repairState reads a collection again in full. When that fails its checks
// too, whatsmeow says so in an event, which asks the phone (stateError).
func (b *Bridge) repairState(name appstate.WAPatchName) error {
	b.repair.mu.Lock()
	defer b.repair.mu.Unlock()
	if r, ok := b.repair.done[name]; ok && time.Since(r.at) < repairFor {
		return r.err
	}
	err := b.cli.FetchAppState(b.ctx, name, true, false)
	if err != nil {
		logf("app state %s: full sync: %v", name, err)
		if !brokenState(err) {
			return err
		}
		err = errRepairing
	} else {
		logf("app state %s: repaired by a full sync", name)
	}
	if b.repair.done == nil {
		b.repair.done = map[appstate.WAPatchName]repaired{}
	}
	b.repair.done[name] = repaired{time.Now(), err}
	return err
}

// stateError must not block: whatsmeow holds its app state lock while it
// waits for the handler.
func (b *Bridge) stateError(e *events.AppStateSyncError) {
	switch {
	case !brokenState(e.Error):
	case e.FullSync:
		go b.askState(e.Name)
	default:
		go b.repairState(e.Name)
	}
}

// askState asks the phone for its own copy of a collection; whatsmeow
// applies the answer.
func (b *Bridge) askState(name appstate.WAPatchName) {
	b.repair.askMu.Lock()
	defer b.repair.askMu.Unlock()
	if time.Since(b.repair.asked[name]) < askEvery {
		return
	}
	if _, err := b.cli.SendPeerMessage(b.ctx, whatsmeow.BuildAppStateRecoveryRequest(name)); err != nil {
		logf("app state %s: asking the phone: %v", name, err)
		return
	}
	logf("app state %s: asked the phone for its copy", name)
	if b.repair.asked == nil {
		b.repair.asked = map[appstate.WAPatchName]time.Time{}
	}
	b.repair.asked[name] = time.Now()
}

func (b *Bridge) stateSynced(e *events.AppStateSyncComplete) {
	if !e.Recovery {
		return
	}
	logf("app state %s: recovered from the phone, v%d", e.Name, e.Version)
	b.dirty.Store(true)
	go func() {
		b.repair.mu.Lock()
		defer b.repair.mu.Unlock()
		delete(b.repair.done, e.Name)
	}()
}
