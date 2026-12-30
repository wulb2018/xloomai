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

/** 侧栏里的一章：名字取自文件的第一行 `# 5　线`、`# 5. Strands`，改了手册不用改这里。 */
const chapter = (dir, file) => ({
  text: read(`../../docs/manual/${dir}${file}.md`).match(/^# (\d+.+?)\r?$/m)[1],
  link: `/${dir}${file}`,
})
const FILES = [
  ['01-start', '02-basics', '03-data', '04-errors'],
  ['05-strands', '06-effects', '07-concurrency', '08-testing'],
  ['09-network', '10-upgrade', '12-files', '13-packages'],
  ['11-reference', '14-system'],
]
const sidebar = (dir, ...titles) => FILES.map((files, i) => ({ text: titles[i], items: files.map((f) => chapter(dir, f)) }))
const editLink = (text) => ({ pattern: `${REPO}/edit/master/docs/manual/:path`, text })

/** 手册目录以外的链接（规范、示例）指到 GitHub 上的文件。 */
function outside(md) {
  md.core.ruler.after('inline', 'outside-links', (state) => {
    for (const block of state.tokens) {
      for (const token of block.children ?? []) {
        const href = token.type === 'link_open' && token.attrGet('href')
        if (!href || /^[a-z]+:|^#/.test(href)) continue
        // 手册的 README.md 在网站上是首页。
        if (/(^|\/)README\.md$/.test(href)) token.attrSet('href', href.replace(/README\.md$/, 'index.md'))
        if (!href.startsWith('../')) continue
        const [path, hash] = href.split('#')
        const file = posix.join('docs/manual', posix.dirname(state.env.relativePath), path)
        if (file.startsWith('docs/manual/')) continue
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
    if (first === '错误') return `<div class="x-code x-wrong"><p>${rest.at(-2).relativePath.startsWith('en/') ? 'Wrong' : '错误的写法'} · ${md.utils.escapeHtml(second)}</p>${html}</div>`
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
  // 放在网址的子目录下时设 DOCS_BASE，例如 GitHub Pages 用 /xloomai/。
  base: process.env.DOCS_BASE || '/',
  srcDir: '../docs/manual',
  outDir: './dist',
  cacheDir: './.cache',
  rewrites: { 'README.md': 'index.md', 'en/README.md': 'en/index.md' },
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
  // 两种语言共用的在这里，各自的文字在 locales 里。
  themeConfig: {
    version,
    repo: REPO,
    logo: { src: '/mark.svg', alt: '' },
    socialLinks: [{ icon: 'github', link: REPO }],
    externalLinkIcon: true,
    search: {
      provider: 'local',
      options: {
        miniSearch: { options: { tokenize }, searchOptions: { tokenize: query, combineWith: 'AND', fuzzy: false, prefix: true } },
        locales: {
          root: {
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
    },
  },
  locales: {
    root: {
      label: '中文',
      lang: 'zh-CN',
      title: 'X 语言手册',
      description: '按学习的顺序讲 X 语言：读完能看懂 AI 写的 X 代码，也能自己写。',
      themeConfig: {
        siteTitle: 'X 语言',
        nav: [
          { text: '手册', link: '/01-start', activeMatch: '^/(0|1[0235])' },
          { text: '速查', link: '/11-reference', activeMatch: '^/1[14]' },
          { text: '语言规范', link: `${REPO}/blob/master/spec/grammar.md` },
        ],
        sidebar: sidebar('', '入门', '核心概念', '做应用', '参考'),
        editLink: editLink('在 GitHub 上修改这一页'),
        outline: { level: [2, 3], label: '本页内容' },
        docFooter: { prev: '上一章', next: '下一章' },
        darkModeSwitchLabel: '外观',
        lightModeSwitchTitle: '换成浅色',
        darkModeSwitchTitle: '换成深色',
        sidebarMenuLabel: '目录',
        returnToTopLabel: '回到顶部',
        langMenuLabel: '换语言',
        skipToContentLabel: '跳到正文',
      },
    },
    en: {
      label: 'English',
      lang: 'en',
      title: 'The X Language Manual',
      description: 'Learn X step by step: read the X code an AI writes, and write your own.',
      themeConfig: {
        siteTitle: 'X Language',
        nav: [
          { text: 'Manual', link: '/en/01-start', activeMatch: '^/en/(0|1[0235])' },
          { text: 'Reference', link: '/en/11-reference', activeMatch: '^/en/1[14]' },
          { text: 'Specification (Chinese)', link: `${REPO}/blob/master/spec/grammar.md` },
        ],
        sidebar: sidebar('en/', 'First steps', 'Core concepts', 'Building applications', 'Reference'),
        editLink: editLink('Edit this page on GitHub'),
        outline: { level: [2, 3], label: 'On this page' },
        docFooter: { prev: 'Previous', next: 'Next' },
      },
    },
  },
})
