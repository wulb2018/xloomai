use std.media
use std.system

/// The host provides a synthetic portal with no screen or printer access.
strand Client @1 {
    need outlet: media.Output@1

    /// Ask for a single pixel using a fresh consent.
    /// request: Synthetic display and operation.
    tool pixel(request: media.Consent) -> Result[Bool, system.SystemErr] uses fire {
        const budget = media.Budget { max_bytes: 4, max_pixels: 1, max_pages: 1 }
        const result = fire outlet.capture(request: request, budget: budget)
            compensate none
        const shot = result?
        return ok(
            shot.accepts(request: request, budget: budget) and shot.image.data == "rgba".bytes(),
        )
    }
}
