//! 读取镜像并准备 Plan。编排方和线内的换线请求共用，准备阶段不改动现有配置。
use super::*;
use std::sync::Weak;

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
    fn open(&self, src: &Path) -> Result<Image, String> {
        match self.loader {
            LoaderKind::Mapped => Ok(Image::Mapped(MappedImage::load(src)?)),
            LoaderKind::System => {
                let staged = self.shadow.stage(src)?;
                Ok(Image::System(Library::open_strand(&staged)?))
            }
        }
    }

    pub(super) fn prepare(&self, src: &Path, plan: Arc<Plan>) -> Result<Prepared, String> {
        Ok(self.describe(self.open(src)?, plan, src)?)
    }

    /// 使用已经读进内存的字节。`src` 只用来找旁边的工具说明，以及供系统加载器使用。
    pub(super) fn prepare_bytes(&self, bytes: &[u8], src: &Path) -> Result<Prepared, Reject> {
        let lib = match self.loader {
            LoaderKind::Mapped => Image::Mapped(MappedImage::from_bytes(bytes)?),
            LoaderKind::System => self.open(src)?,
        };
        self.describe(lib, Arc::default(), src)
    }

    fn describe(&self, lib: Image, plan: Arc<Plan>, src: &Path) -> Result<Prepared, Reject> {
        let desc = lib.desc()?;
        let header = unsafe { read_header(&lib, desc)? };
        let plan = self.prepare_v5(&lib, desc, &header, plan, Some(src))?;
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
