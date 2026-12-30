# 手册网站

把 [`docs/manual/`](../docs/manual/README.md) 做成网页，发布在 <https://wulb2018.github.io/xloomai/>，英文版在 <https://wulb2018.github.io/xloomai/en/>。用 [VitePress](https://vitepress.dev/zh/) 生成。

**正文只在 `docs/manual/`，英文在 `docs/manual/en/`。** 改手册不用动这里，合入 `master` 以后网站自动更新（[`manual.yml`](../.github/workflows/manual.yml)）。加了新的一章，在 `.vitepress/config.mjs` 的 `FILES` 里加上文件名。

在本机看，要装 Node.js 22 以上：

```powershell
cd site
npm ci
npm run build
npm run preview
```

然后打开 <http://localhost:4173>。

- 侧栏的章名取自每一章的第一行，版本号取自根目录的 `Cargo.toml`，X 的代码颜色取自 `editors/vscode/syntaxes/`。
- 第 1 章（中文和英文）里安装包的下载链接写着具体版本。发新版以后，等安装包能下载了，再把链接换成新的。
- 指向手册以外的链接，例如规范和示例，在网页上会打开 GitHub 上 `master` 的文件。
- 链接指向不存在的页面时，`npm run build` 报错。
