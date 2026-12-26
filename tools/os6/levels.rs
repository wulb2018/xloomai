//! L25 local input meter. Only explicit --capture with one unique label opens a device.
use std::io;

#[derive(Default)]
struct Levels {
    samples: usize,
    peak: u16,
    squares: u64,
    clipped: usize,
}

impl Levels {
    fn add(&mut self, data: &[i16]) {
        for &v in data {
            let n = v.unsigned_abs();
            self.peak = self.peak.max(n);
            self.squares += u64::from(n).pow(2);
            self.clipped += usize::from(v == i16::MAX || v == i16::MIN);
        }
        self.samples += data.len();
    }

    fn report(&self, second: usize) {
        let rms = (self.squares as f64 / self.samples.max(1) as f64).sqrt();
        println!(
            "second={second} samples={} peak={} rms={rms:.1} clipped={}",
            self.samples, self.peak, self.clipped
        );
    }
}

#[cfg(windows)]
fn device(args: &[String]) -> io::Result<()> {
    use std::time::{Duration, Instant};
    use x_mic::pcm::{Catalog, WinMm};
    let catalog = Catalog::default();
    catalog.replace(WinMm::enumerate(true))?;
    let inputs = catalog.devices();
    if args.is_empty() {
        for input in &inputs {
            println!("{:?}", input.label);
        }
        println!("inputs={} opened=0", inputs.len());
        return Ok(());
    }
    if args.len() != 2 || args[0] != "--capture" || args[1].trim().is_empty() {
        return Err(io::Error::other("expected --capture and exact input name"));
    }
    let mut found = inputs.iter().filter(|d| d.label == args[1]);
    let selected = found.next().ok_or(io::ErrorKind::NotFound)?;
    if found.next().is_some() {
        return Err(io::Error::other("ambiguous input name"));
    }
    let mut bins: [Levels; 6] = Default::default();
    let mut stream = catalog.open(selected, true, 16000)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(6) {
        if let Some(mut data) = stream.capture()? {
            if let Some(bin) = bins.get_mut(start.elapsed().as_secs() as usize) {
                bin.add(&data);
            }
            data.fill(0);
        } else {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    drop(stream);
    catalog.replace(Vec::new())?;
    if catalog.current(selected.epoch) {
        return Err(io::Error::other("stale device generation"));
    }
    println!("stream_dropped=true selection_revoked=true");
    for (i, bin) in bins.iter().enumerate() {
        bin.report(i + 1);
    }
    if bins.iter().all(|b| b.samples == 0) {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--synthetic"] {
        let mut levels = Levels::default();
        levels.add(&[0, 511, -512, i16::MIN, i16::MAX]);
        levels.report(1);
        return Ok(());
    }
    #[cfg(windows)]
    return device(&args);
    #[cfg(not(windows))]
    Err(io::ErrorKind::Unsupported.into())
}
