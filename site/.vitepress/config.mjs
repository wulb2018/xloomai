// 手册网站。正文就是 docs/manual/ 里的 Markdown，这里只管怎样显示，不放正文。
import { readFileSync } from 'node:fs'
import { posix } from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vitepress'

const REPO = 'https://github.com/wulb2018/xloomai'
const local = (path) => fileURLToPath(new URL(path, import.meta.url))
const read = (path) => readFileSync(local(path), 'utf8')
const grammar = (file, name) => ({
  ...JSON.parse(read(`../../editors/vscode/syntaxes/${file}.tmLanguage.json`)),
  name,
})
const version = read('../../Cargo.toml').match(/^version = "(.+)"/m)[1]

/** 侧栏里的一章：名字取自文件的第一行 `# 5　线`，改了手册不用改这里。 */
const chapter = (file) => ({
  text: read(`../../docs/manual/${file}.md`).match(/^# (\d+　.+?)\r?$/m)[1],
  link: `/${file}`,
})
const group = (text, ...files) => ({ text, items: files.map(chapter) })

/** 手册目录以外的链接（规范、示例）指到 GitHub 上的文件。 */
function outside(md) {
  md.core.ruler.after('inline', 'outside-links', (state) => {
    for (const block of state.tokens) {
      for (const token of block.children ?? []) {
        const href = token.type === 'link_open' && token.attrGet('href')
        if (!href || !href.startsWith('../')) continue
        const [path, hash] = href.split('#')
        const file = posix.join('docs/manual', path)
        const kind = path.endsWith('/') ? 'tree' : 'blob'
        token.attrSet('href', `${REPO}/${kind}/master/${file}${hash ? `#${hash}` : ''}`)
      }
    }
  })
}

/**
 * 手册里代码块的第一行不只写语言（见 compiler/cli/tests/manuals.rs）：
 * `x 包名/文件.x`、`pack 包名/x.pack` 显示文件名，`x 错误 X0301` 标明是错误的写法。
 */
function captions(md) {
  const fence = md.renderer.rules.fence
  md.renderer.rules.fence = (tokens, i, ...rest) => {
    const token = tokens[i]
    const [lang, first, second] = token.info.trim().split(/\s+/)
    if (lang !== 'x' && lang !== 'pack') return fence(tokens, i, ...rest)
    token.info = lang
    const html = fence(tokens, i, ...rest)
    if (first === '错误') return `<div class="x-code x-wrong"><p>错误的写法 · ${md.utils.escapeHtml(second)}</p>${html}</div>`
    if (first?.includes('/')) return `<div class="x-code"><p>${md.utils.escapeHtml(first)}</p>${html}</div>`
    return html
  }
}

// 下面两个函数会原样送到网页里，不能用外面的东西。
/** 正文怎么拆：中文没有空格，拆成一个个相邻的两字，搜“换线”才找得到。 */
function tokenize(text) {
  const out = []
  for (const [run] of text.toLowerCase().matchAll(/\p{Script=Han}+|[\p{L}\p{N}_]+/gu)) {
    if (!/\p{Script=Han}/u.test(run)) {
      out.push(run)
      if (run.includes('_')) out.push(...run.split('_').filter(Boolean))
      continue
    }
    for (let i = 0; i < run.length - 1; i++) out.push(run.slice(i, i + 2))
    out.push(run.slice(-1))
  }
  return out
}

/** 要搜的话怎么拆：先分成词，“换线失败”分别找“换”“线”“失败”，不要求连在一起。 */
function query(text) {
  const words = [...new Intl.Segmenter('zh', { granularity: 'word' }).segment(text.toLowerCase())]
  return words.filter((w) => w.isWordLike).flatMap(({ segment: w }) => {
    if (!/\p{Script=Han}/u.test(w) || w.length < 3) return [w]
    return Array.from({ length: w.length - 1 }, (_, i) => w.slice(i, i + 2))
  })
}

export default defineConfig({
  lang: 'zh-CN',
  title: 'X 语言手册',
  description: '按学习的顺序讲 X 语言：读完能看懂 AI 写的 X 代码，也能自己写。',
  // 放在网址的子目录下时设 DOCS_BASE，例如 GitHub Pages 用 /xloomai/。
  base: process.env.DOCS_BASE || '/',
  srcDir: '../docs/manual',
  outDir: './dist',
  cacheDir: './.cache',
  rewrites: { 'README.md': 'index.md' },
  cleanUrls: true,
  head: [['link', { rel: 'icon', type: 'image/svg+xml', href: `${process.env.DOCS_BASE || '/'}mark.svg` }]],
  vite: {
    publicDir: local('../public'),
    // 正文在这个目录外面，从那里找不到 vue。
    resolve: { alias: [{ find: /^vue(?=\/|$)/, replacement: local('../node_modules/vue') }] },
  },
  markdown: {
    languages: [grammar('x', 'x'), grammar('x-pack', 'pack')],
    theme: { light: 'github-light', dark: 'github-dark' },
    config(md) {
      outside(md)
      captions(md)
    },
  },
  themeConfig: {
    version,
    repo: REPO,
    logo: { src: '/mark.svg', alt: '' },
    siteTitle: 'X 语言',
    nav: [
      { text: '手册', link: '/01-start', activeMatch: '^/(0|1[0235])' },
      { text: '速查', link: '/11-reference', activeMatch: '^/1[14]' },
      { text: '语言规范', link: `${REPO}/blob/master/spec/grammar.md` },
    ],
    sidebar: [
      group('入门', '01-start', '02-basics', '03-data', '04-errors'),
      group('核心概念', '05-strands', '06-effects', '07-concurrency', '08-testing'),
      group('做应用', '09-network', '10-upgrade', '12-files', '13-packages'),
      group('参考', '11-reference', '14-system'),
    ],
    socialLinks: [{ icon: 'github', link: REPO }],
    editLink: { pattern: `${REPO}/edit/master/docs/manual/:path`, text: '在 GitHub 上修改这一页' },
    outline: { level: [2, 3], label: '本页内容' },
    docFooter: { prev: '上一章', next: '下一章' },
    darkModeSwitchLabel: '外观',
    lightModeSwitchTitle: '换成浅色',
    darkModeSwitchTitle: '换成深色',
    sidebarMenuLabel: '目录',
    returnToTopLabel: '回到顶部',
    skipToContentLabel: '跳到正文',
    externalLinkIcon: true,
    search: {
      provider: 'local',
      options: {
        miniSearch: { options: { tokenize }, searchOptions: { tokenize: query, combineWith: 'AND', fuzzy: false, prefix: true } },
        translations: {
          button: { buttonText: '搜索', buttonAriaLabel: '搜索手册' },
          modal: {
            displayDetails: '显示详细内容',
            resetButtonTitle: '清空',
            backButtonTitle: '关闭',
            noResultsText: '没有找到',
            footer: { selectText: '打开', navigateText: '选择', closeText: '关闭' },
          },
        },
      },
    },
  },
})
