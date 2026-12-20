//! 包清单 `x.pack`（spec/grammar.md 第 8 节）。
//!
//! 解析器在包管理的 crate 里（`x_pack::manifest`，排期 T2），这里直接用它，名字解析和包管理读到的是同一份清单。

pub use x_pack::manifest::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_nums(s: &str) -> Option<Vec<u64>> {
        s.split('.').map(|p| if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) { None } else { p.parse().ok() }).collect()
    }

    #[test]
    fn reads_a_full_pack() {
        let src = "// 注释\npack photo_tools @1.4.0\n/// 一组图像处理线。\n\ndepend acme_canvas @2.1 from git \"https://x\" tag \"v2.1.0\"\ndepend shapes from path \"../shapes\"\n";
        let (p, d) = parse(src);
        assert!(d.is_empty(), "{d:?}");
        let p = p.unwrap();
        assert_eq!(p.name, "photo_tools");
        assert_eq!(p.version, SemVer { major: 1, minor: 4, patch: 0 });
        assert_eq!(p.deps.len(), 2);
        assert_eq!(p.deps[1].source, Source::Path("../shapes".into()));
        assert_eq!(p.deps[1].line, 6);
    }

    #[test]
    fn version_requirements() {
        let r = |s: &str| VerReq { parts: parse_nums(s).unwrap(), text: s.into() };
        let v = |a, b, c| SemVer { major: a, minor: b, patch: c };
        assert!(r("2.1").accepts(v(2, 3, 0)));
        assert!(!r("2.1").accepts(v(2, 0, 9)));
        assert!(!r("2").accepts(v(3, 0, 0)));
        assert!(r("0.3").accepts(v(0, 3, 5)));
        assert!(!r("0.3").accepts(v(0, 4, 0)));
    }

    #[test]
    fn reports_errors() {
        assert_eq!(parse("").1[0].code, "X0150");
        assert_eq!(parse("pack a @1.0\n").1.len(), 1);
        assert_eq!(parse("pack a @1.0.0\ndepend b from path \"x\"\ndepend b from path \"y\"\n").1[0].line, 3);
        assert_eq!(parse("pack a @1.0.0\nfoo\n").1[0].line, 2);
    }
}
