<script setup>
// 右上角的“复制本页”：复制 Markdown 原文，方便贴给 AI。
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useData, useRoute } from 'vitepress'

const sources = import.meta.glob('../../../docs/manual/**/*.md', { query: '?raw', import: 'default' })
const { lang, page, theme } = useData()
const route = useRoute()
const TEXT = {
  zh: {
    copy: '复制本页', copied: '已复制', failed: '没有复制成', more: '更多',
    markdown: ['复制 Markdown', '贴给 AI，或者自己存一份'],
    source: ['在 GitHub 上看', '这一页的原文和修改记录'],
    skill: ['给 AI 用的语法手册', '让 AI 写 X 代码时给它这一份'],
  },
  en: {
    copy: 'Copy page', copied: 'Copied', failed: 'Could not copy', more: 'More',
    markdown: ['Copy as Markdown', 'Paste it into an AI, or keep a copy'],
    source: ['View on GitHub', 'The source of this page and its history'],
    skill: ['Language guide for AI (Chinese)', 'Give this to an AI that writes X for you'],
  },
}
const t = computed(() => TEXT[lang.value === 'en' ? 'en' : 'zh'])
const open = ref(false)
const state = ref('')
const root = ref()
let timer

async function copy() {
  open.value = false
  try {
    const text = await sources[`../../../docs/manual/${page.value.filePath}`]()
    await navigator.clipboard.writeText(text)
    state.value = t.value.copied
  } catch {
    state.value = t.value.failed
  }
  clearTimeout(timer)
  timer = setTimeout(() => (state.value = ''), 2000)
}
const outside = (e) => root.value?.contains(e.target) || (open.value = false)
onMounted(() => document.addEventListener('click', outside))
onBeforeUnmount(() => document.removeEventListener('click', outside))
watch(() => route.path, () => (open.value = false))
</script>

<template>
  <div ref="root" class="x-copy" @keydown.esc="open = false">
    <button type="button" @click="copy">
      <svg viewBox="0 0 24 24" aria-hidden="true"><rect x="9" y="9" width="12" height="12" rx="2" /><path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1" /></svg>
      <span aria-live="polite">{{ state || t.copy }}</span>
    </button>
    <button type="button" :aria-label="t.more" :aria-expanded="open" @click="open = !open">
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6 9 6 6 6-6" /></svg>
    </button>
    <div v-if="open" class="x-menu">
      <button type="button" @click="copy">{{ t.markdown[0] }}<small>{{ t.markdown[1] }}</small></button>
      <a :href="`${theme.repo}/blob/master/docs/manual/${page.filePath}`" target="_blank" rel="noreferrer">{{ t.source[0] }}<small>{{ t.source[1] }}</small></a>
      <a :href="`${theme.repo}/tree/master/skills/x-lang`" target="_blank" rel="noreferrer">{{ t.skill[0] }}<small>{{ t.skill[1] }}</small></a>
    </div>
  </div>
</template>
