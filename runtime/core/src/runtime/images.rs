//! 读取镜像并准备 Plan。编排方和线内的换线请求共用，准备阶段不改动现有配置。
use super::*;
use std::sync::Weak;

#[derive(Clone, Copy)]
pub(crate) enum Doc<'a> {
    /// 在镜像旁边。
    Beside,
    /// 已经给了，缺少时也不查磁盘。
    Given(Option<&'a [u8]>),
}

/// 准备没有通过的原因。换掉自己时要把两种情况分开告诉线（xir.md 7.6）。
pub(crate) enum Reject {
    /// 镜像本身不可用。
    Image(String),
    /// 镜像没有问题，但膜绑定不上。
    Assembly(String),
}

impl From<String> for Reject {
    fn from(msg: String) -> Self {
        Self::Image(msg)
    }
}

impl From<&str> for Reject {
    fn from(msg: &str) -> Self {
        Self::Image(msg.into())
    }
}

impl From<Reject> for String {
    fn from(r: Reject) -> Self {
        match r {
            Reject::Image(msg) | Reject::Assembly(msg) => msg,
        }
    }
}

pub(crate) struct Images {
    pub(super) loader: LoaderKind,
    pub(super) shadow: ShadowDir,
    pub(super) clock: x_execution::scheduler::Clock,
    pub(super) membranes: membrane::Registry,
    pub(super) testing: Option<Arc<v5::testing::Session>>,
    pub(super) live_region_bytes: Arc<AtomicUsize>,
    /// Inner 持有本对象，反向只能持弱引用。
    pub(super) inner: Weak<Mutex<Inner>>,
}

impl Images {
    pub(super) fn prepare(&self, src: &Path, plan: Arc<Plan>) -> Result<Prepared, String> {
        let bytes =
            std::fs::read(src).map_err(|e| format!("cannot read strand {}: {e}", src.display()))?;
        let lib = self
            .open(&bytes, src)
            .map_err(|e| format!("{}: {e}", src.display()))?;
        Ok(self.describe(lib, plan, &bytes, src, Doc::Beside)?)
    }

    /// 使用已经读进内存的字节。`src` 只用来找旁边的工具说明，以及供系统加载器使用。
    pub(super) fn prepare_bytes(&self, bytes: &[u8], src: &Path) -> Result<Prepared, Reject> {
        self.describe(
            self.open(bytes, src)?,
            Arc::default(),
            bytes,
            src,
            Doc::Beside,
        )
    }

    pub(super) fn prepare_given(
        &self,
        bytes: &[u8],
        at: &Path,
        tools: Option<&[u8]>,
    ) -> Result<Prepared, String> {
        let lib = Image::Mapped(MappedImage::from_bytes(bytes)?);
        Ok(self.describe(lib, Arc::default(), bytes, at, Doc::Given(tools))?)
    }

    fn open(&self, bytes: &[u8], src: &Path) -> Result<Image, String> {
        match self.loader {
            LoaderKind::Mapped => Ok(Image::Mapped(MappedImage::from_bytes(bytes)?)),
            LoaderKind::System => {
                let staged = self.shadow.stage(src)?;
                Ok(Image::System(Library::open_strand(&staged)?))
            }
        }
    }

    fn describe(
        &self,
        lib: Image,
        plan: Arc<Plan>,
        bytes: &[u8],
        src: &Path,
        doc: Doc<'_>,
    ) -> Result<Prepared, Reject> {
        let desc = lib.desc()?;
        let mut header = unsafe { read_header(&lib, desc)? };
        let plan = self.prepare_v5(&lib, desc, &header, plan, Some((bytes, src, doc)))?;
        // 写了 `many` 的不参加配对。
        if let Some(m) = &plan.native {
            let ports = &m.many;
            let named = |key: &String| ports.needs.iter().any(|n| n.key == *key);
            header.needs.retain(|n| !named(&n.key));
            let mut many = ports.order.iter();
            header.gives.retain(|_| many.next() != Some(&true));
        }
        Ok(Prepared {
            exports: Default::default(),
            keeps: Default::default(),
            lineage: Default::default(),
            lib,
            desc,
            header,
            plan,
        })
    }
}
