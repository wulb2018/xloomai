use std.vault
use std.voice
use std.media

/// Synthetic policy probes. No credentials, microphones, documents or desktop access.
strand Policies @1 {
    /// Compare a copied credential reference with the current binding.
    /// live: Synthetic context supplied by the caller.
    tool migration(live: vault.Binding) -> vault.Action {
        const binding = vault.Binding {
            subject: "u".bytes(),
            authority: "test",
            instance: "i".bytes(),
            caller: "p".bytes(),
            target: "local",
            purpose: "demo",
            grant: 1,
        }
        const old = vault.Reference {
            slot: "demo",
            generation: 1,
            binding: binding,
            backend: vault.Backend.memory,
        }
        const next = vault.Reference {
            slot: "demo",
            generation: 2,
            binding: binding,
            backend: vault.Backend.platform,
        }
        const change = vault.Change {
            operation: "move",
            prior: old,
            destination: vault.Backend.platform,
            kind: vault.ChangeKind.transfer,
        }
        const journal = vault.Journal {
            change: change,
            revision: 2,
            stage: vault.Stage.copied,
            candidate: some(next),
            current: old,
        }
        return journal.plan(change: change, live: live, rollback: false)
    }

    /// Check stale device selection and sleep with no speech.
    tool audio() -> Bool {
        const old = voice.Device {
            id: "mic".bytes(),
            epoch: 1,
            label: "test",
            is_default: true,
            input: true,
            output: false,
        }
        var current = old
        set current.epoch = 2
        const opts = voice.Options {
            silence_ms: 3000,
            limit_ms: 60000,
            recognizer: voice.Recognizer.local_system,
        }
        const initial = voice.begin(id: 1, now: 0, options: opts) else {
            return false
        }
        var s = initial
        const expired = s.accept(id: 1, now: 60001, signal: voice.Signal.tick)
        const late = s.accept(id: 1, now: 60002, signal: voice.Signal.transcript("late"))
        return expired == voice.Step.cancelled and late == voice.Step.ignored and voice.select(
            devices: [current],
            wanted: some(old),
            recording: true,
        ).is_none() and voice.select(
            devices: [current],
            wanted: none,
            recording: true,
        ) == some(current) and not voice.usable("".bytes()) and not voice.usable(
            "x".bytes(),
        ) and voice.usable(
            "xy".bytes(),
        )
    }

    /// Reject another display, stale consent and oversized geometry before allocation.
    tool preview() -> Bool {
        const b = media.Budget { max_bytes: 4, max_pixels: 1, max_pages: 2 }
        const img = media.Raster {
            size: media.Extent { width: 1, height: 1 },
            stride: 4,
            data: "rgba".bytes(),
        }
        const request = media.Consent {
            target: media.Target.desktop("one".bytes()),
            generation: 1,
            operation: 1,
        }
        const shot = media.Shot { consent: request, image: img }
        var other = request
        set other.target = media.Target.desktop("two".bytes())
        var newer = request
        set newer.generation = 2
        const huge = media.Extent { width: 9223372036854775807, height: 2 }
        const pages = media.PageView.page(number: 1, total: 9223372036854775807, value: img)
        return shot.accepts(
            request: request,
            budget: b,
        ) and not shot.accepts(
            request: other,
            budget: b,
        ) and not shot.accepts(request: newer, budget: b) and not b.fits(huge) and not pages.valid(
            number: some(1),
            budget: b,
        )
    }
}
