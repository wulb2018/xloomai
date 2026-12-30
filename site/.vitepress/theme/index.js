import { h } from 'vue'
import { useData } from 'vitepress'
// 不带网络字体：正文用读者电脑上的中文字体。
import DefaultTheme from 'vitepress/theme-without-fonts'
import CopyPage from './CopyPage.vue'
import './style.css'

export default {
  extends: DefaultTheme,
  Layout: {
    setup() {
      const { theme } = useData()
      return () =>
        h(DefaultTheme.Layout, null, {
          'nav-bar-title-after': () => h('span', { class: 'x-version' }, theme.value.version),
          'doc-before': () => h(CopyPage),
        })
    },
  },
}
