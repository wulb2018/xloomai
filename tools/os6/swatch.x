use std.media
use std.system

/// One pixel of the dedicated L26 window selected through the system portal.
strand Client @1 {
    need outlet: media.Output@1

    /// Accept the teal center pixel only for this exact request.
    /// request: One operation, never reused for a second portal prompt.
    tool check(request: media.Consent) -> Result[Bool, system.SystemErr] uses fire {
        const budget = media.Budget { max_bytes: 4, max_pixels: 1, max_pages: 1 }
        const result = fire outlet.capture(request: request, budget: budget)
            compensate none
        const shot = result?
        return ok(
            shot.accepts(request: request, budget: budget) and
            shot.image.data == Bytes.of([0, 255, 255, 255]),
        )
    }
}
