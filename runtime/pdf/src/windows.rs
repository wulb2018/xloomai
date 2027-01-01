//! 页数和画图用 `Windows.Data.Pdf`，文字用同一个组件里给 Windows 搜索用的过滤器。
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Once;
use windows::core::{Interface, GUID, HRESULT, HSTRING, PWSTR};
use windows::Data::Pdf::{PdfDocument, PdfPage};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapEncoder, BitmapPixelFormat};
use windows::Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Win32::Globalization::{NormalizationKC, NormalizeString};
use windows::Win32::Graphics::Direct2D::Common::D2D_COLOR_F;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::Win32::Storage::IndexServer::{IFilter, CHUNK_TEXT, STAT_CHUNK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, IPersistStream, CLSCTX_INPROC_SERVER, STGM_READ,
    STGM_SHARE_DENY_NONE,
};
use windows::Win32::System::WinRT::CreateRandomAccessStreamOnFile;
use windows::Win32::System::WinRT::Pdf::{PdfCreateRenderer, PDF_RENDER_PARAMS};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

const LARGEST: f64 = 8000.0;
/// `Windows.Data.Pdf.dll` 里的“Reader Search Handler”。
const FILTER: GUID = GUID::from_u128(0x6C337B26_3E38_4F98_813B_FBA18BAB64F5);

const ERROR_WRONG_PASSWORD: HRESULT = HRESULT(0x8007052B_u32 as i32);
const FILTER_E_PASSWORD: HRESULT = HRESULT(0x8004170B_u32 as i32);
const FILTER_E_END_OF_CHUNKS: HRESULT = HRESULT(0x80041700_u32 as i32);
const FILTER_S_LAST_TEXT: HRESULT = HRESULT(0x00041709);

pub fn pages(file: &Path) -> Result<u32, String> {
    with(file, |name| open(name)?.PageCount())
}

pub fn draw(file: &Path, page: u32, width: u32) -> Result<Vec<u8>, String> {
    let count = pages(file)?;
    if page == 0 || page > count {
        return Err(format!(
            "there is no page {page}; this PDF has {count} pages"
        ));
    }
    with(file, |name| {
        let page = open(name)?.GetPage(page - 1)?;
        let size = page.Size()?;
        let (w, h) = (f64::from(size.Width), f64::from(size.Height));
        let scale = (f64::from(width) / w).min(LARGEST / w).min(LARGEST / h);
        let [width, height] = [w, h].map(|n| (n * scale).round().max(1.0) as u32);
        png(&render(&page, width, height)?, width, height)
    })
}

/// 画成一行一行的 BGRA。
///
/// 不用 `PdfPage::RenderToStreamAsync`：它把显卡设备留到进程退出时才放，这时别的线程
/// 已经被系统结束，有的显卡驱动会一直等它们，进程就退不出去。这里用软件画，画完就放掉。
fn render(page: &PdfPage, width: u32, height: u32) -> windows::core::Result<Vec<u8>> {
    let mut shape = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let params = PDF_RENDER_PARAMS {
        DestinationWidth: width,
        DestinationHeight: height,
        BackgroundColor: D2D_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        },
        IgnoreHighContrast: true,
        ..Default::default()
    };
    let (mut device, mut context) = (None, None);
    let (mut canvas, mut copy) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (device, context) = (device.unwrap(), context.unwrap());
        device.CreateTexture2D(&shape, None, Some(&mut canvas))?;
        let canvas = canvas.unwrap();
        PdfCreateRenderer(&device.cast::<IDXGIDevice>()?)?.RenderPageToSurface(
            page,
            &canvas.cast::<IDXGISurface>()?,
            Default::default(),
            Some(&params),
        )?;
        // 复制到能读的地方。
        shape.Usage = D3D11_USAGE_STAGING;
        shape.BindFlags = 0;
        shape.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        device.CreateTexture2D(&shape, None, Some(&mut copy))?;
        let copy = copy.unwrap();
        context.CopyResource(&copy, &canvas);
        let mut view = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut view))?;
        let line = width as usize * 4;
        let mut pixels = Vec::with_capacity(line * height as usize);
        for y in 0..height as usize {
            let start = view.pData.cast::<u8>().add(y * view.RowPitch as usize);
            pixels.extend(std::slice::from_raw_parts(start, line));
        }
        context.Unmap(&copy, 0);
        Ok(pixels)
    }
}

fn png(pixels: &[u8], width: u32, height: u32) -> windows::core::Result<Vec<u8>> {
    let out = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::PngEncoderId()?, &out)?.join()?;
    let format = BitmapPixelFormat::Bgra8;
    encoder.SetPixelData(
        format,
        BitmapAlphaMode::Ignore,
        width,
        height,
        96.0,
        96.0,
        pixels,
    )?;
    encoder.FlushAsync()?.join()?;
    let reader = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
    let mut png = vec![0; out.Size()? as usize];
    reader.LoadAsync(png.len() as u32)?.join()?;
    reader.ReadBytes(&mut png)?;
    Ok(png)
}

pub fn text(file: &Path) -> Result<Vec<String>, String> {
    with(file, |name| unsafe {
        let filter: IFilter = CoCreateInstance(&FILTER, None, CLSCTX_INPROC_SERVER)?;
        let mode = (STGM_READ | STGM_SHARE_DENY_NONE).0;
        let stream = SHCreateStreamOnFileEx(name, mode, 0, false, None)?;
        filter.cast::<IPersistStream>()?.Load(&stream)?;
        HRESULT(filter.Init(0, &[], &mut 0)).ok()?;
        // 前面几段是标题、作者之类，后面一页一段文字。
        let mut pages = vec![];
        loop {
            let mut chunk = STAT_CHUNK::default();
            match HRESULT(filter.GetChunk(&mut chunk)) {
                FILTER_E_END_OF_CHUNKS => return Ok(pages),
                got => got.ok()?,
            }
            if chunk.flags == CHUNK_TEXT {
                pages.push(chunk_text(&filter));
            }
        }
    })
}

unsafe fn chunk_text(filter: &IFilter) -> String {
    let mut all = vec![];
    let mut block = [0; 4096];
    loop {
        let mut len = block.len() as u32;
        let got = HRESULT(filter.GetText(&mut len, PWSTR(block.as_mut_ptr())));
        if got.is_err() {
            break;
        }
        all.extend(&block[..len as usize]);
        if got == FILTER_S_LAST_TEXT {
            break;
        }
    }
    let text = String::from_utf16_lossy(&all);
    text.trim().chars().map(plain).collect()
}

/// 浏览器、WPS 存的 PDF 里，有些字用了长得一样的部首编码，换成平常的字才搜得到。
fn plain(c: char) -> char {
    // 简体的部首没有标准的对应，系统的转换不管。
    const RADICALS: &str = "⺠民⻁虎⻄西⻅见⻆角⻉贝⻋车⻓长⻔门⻘青⻙韦⻚页⻛风⻜飞⻝食⻢马⻣骨⻤鬼⻥鱼⻦鸟⻧卤⻨麦⻩黄⻬齐⻮齿⻰龙⻳龟";
    match c {
        '\u{2e80}'..='\u{2eff}' => {
            let mut chars = RADICALS.chars();
            chars
                .find(|r| *r == c)
                .and_then(|_| chars.next())
                .unwrap_or(c)
        }
        '\u{2f00}'..='\u{2fd5}' => {
            let mut out = [0; 8];
            unsafe { NormalizeString(NormalizationKC, &[c as u16], Some(&mut out)) };
            char::from_u32(out[0].into())
                .filter(|c| *c != '\0')
                .unwrap_or(c)
        }
        c => c,
    }
}

fn open(name: &HSTRING) -> windows::core::Result<PdfDocument> {
    // 0 是只读（`FileAccessMode::Read`）。
    let stream: IRandomAccessStream = unsafe { CreateRandomAccessStreamOnFile(name, 0)? };
    PdfDocument::LoadFromStreamAsync(&stream)?.join()
}

/// 在单独的线程上做，不管调用的线程怎样设置过 COM。
fn with<T: Send>(
    file: &Path,
    act: impl FnOnce(&HSTRING) -> windows::core::Result<T> + Send,
) -> Result<T, String> {
    let shown = file.display();
    let failed = |e: std::io::Error| format!("cannot open {shown}: {e}");
    // 先看一眼，系统组件给的原因看不出是哪种错。
    let mut start = vec![];
    let opened = File::open(file).map_err(failed)?;
    opened.take(1024).read_to_end(&mut start).map_err(failed)?;
    if !start.windows(5).any(|w| w == b"%PDF-") {
        return Err(format!("{shown} is not a PDF"));
    }
    let name = HSTRING::from(std::path::absolute(file).map_err(failed)?.as_path());
    let done = std::thread::scope(|threads| {
        let work = || {
            // 只开一次，不关：关了再开，留着的系统组件会失效。
            static STARTED: Once = Once::new();
            STARTED.call_once(|| drop(unsafe { CoIncrementMTAUsage() }));
            act(&name)
        };
        threads.spawn(work).join().unwrap()
    });
    done.map_err(|e| match e.code() {
        ERROR_WRONG_PASSWORD | FILTER_E_PASSWORD => {
            format!("{shown} has a password and cannot be opened")
        }
        code => format!(
            "cannot read {shown}; the file may be damaged ({:#010x})",
            code.0
        ),
    })
}
