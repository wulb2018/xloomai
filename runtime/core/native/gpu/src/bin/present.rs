//! Run one tool in a trusted image. Only the named caller and key receive graphics.
mod runner;
use std::io::Read;
fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut request = runner::Invocation {
        validate_result: |_| true,
        validate_pixels: |_, _| true,
        image: args.next().ok_or("expected image")?.into(),
        strand: args.next().ok_or("expected caller")?,
        key: args.next().ok_or("expected graphics key")?,
        tool: args.next().ok_or("expected tool")?,
        input: String::new(),
        providers: Vec::new(),
    };
    let (mut offscreen, mut software) = (false, false);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--offscreen" => offscreen = true,
            "--allow-software" => software = true,
            "--provider" if request.providers.len() < 16 => request
                .providers
                .push(args.next().ok_or("expected provider image")?.into()),
            _ => return Err("unexpected option or too many providers".into()),
        }
    }
    std::io::stdin()
        .take(1_048_577)
        .read_to_string(&mut request.input)
        .map_err(|e| e.to_string())?;
    if request.input.len() > 1_048_576 {
        return Err("tool arguments exceed 1 MiB".into());
    }
    runner::launch(request, offscreen, software)
}
