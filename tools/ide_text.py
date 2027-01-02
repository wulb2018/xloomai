"""IDE 页面译文的提取、生成和核对。只依赖 Python 标准库。"""
import argparse
from collections import Counter
from html import escape, unescape
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
UI = ROOT / 'ide/desktop/ui'
HAN = re.compile(r'[\u3400-\u9fff\uf900-\ufaff\U00020000-\U000323af]')
FULL = re.compile(r'[\u3000-\u3002\u3008-\u3011\u3014-\u301b\uff01-\uff0f\uff1a-\uff20\uff3b-\uff40\uff5b-\uff65]')
ZH_COMMAND = re.compile(r'(?<![\w/])/[\u3400-\u9fff]+')
EN_COMMAND = re.compile(r'(?<![\w/])/[a-z][a-z0-9_-]*')
SLOT = re.compile(r'\{([1-9][0-9]*)\}')
ATTRS = {'title', 'placeholder', 'aria-label', 'alt', 'data-text'}


class Translate:
    def __init__(self, lang, table):
        self.lang, self.table = lang, table
        self.keys = set()
        self.issues = []
        self.source = ''

    def lookup(self, key, parts=(), quote=''):
        if not (HAN.search(key) or FULL.search(key)):
            return SLOT.sub(lambda m: parts[int(m[1])-1], key) if parts else key
        self.keys.add(key)
        text = self.table.get(key, key)
        if Counter(SLOT.findall(key)) != Counter(SLOT.findall(text)):
            self.issues.append(f'{key}: 插值不一致')
            return key
        if quote and text != key:
            text = text.replace(quote, '\\' + quote)
        if parts:
            text = SLOT.sub(lambda m: parts[int(m[1])-1], text)
        return text

    def code(self, src, kind='js'):
        return Scanner(self, src, kind).scan()[0]

    def html(self, src):
        parser = Page(self, src)
        parser.feed(src)
        parser.close()
        for a, b, text in reversed(parser.edits):
            src = src[:a] + text + src[b:]
        return src


class Scanner:
    def __init__(self, tr, src, kind):
        self.tr, self.s, self.kind = tr, src, kind

    def string(self, at, quote, change):
        s, js = self.s, self.kind == 'js'
        i = at + len(quote)
        chunks, parts = [], []
        while i < len(s):
            if s.startswith(quote, i):
                key = ''.join(chunks)
                if change:
                    if self.kind == 'rust':
                        key = json.loads('"' + key + '"')
                    key = self.tr.lookup(key, parts, quote)
                    if self.kind in ('js', 'x') and key == 'zh-CN':
                        key = self.tr.lang
                return quote + key + quote, i+len(quote)
            if (js and quote == '`' and s.startswith('${', i)) or (self.kind == 'x' and s.startswith('\\{', i)):
                expr, end = self.scan(i+2, nested=True)
                parts.append(s[i:i+2] + expr + '}')
                chunks.append('{' + str(len(parts)) + '}')
                i = end
            elif s[i] == '\\':
                chunks.append(s[i:i+2])
                i += 2
            else:
                chunks.append(s[i])
                i += 1
        raise ValueError(f'{self.tr.source}: 字符串没有结束 {s[at:at+40]}')

    def regex(self, at):
        i, bracket = at+1, False
        while i < len(self.s):
            ch = self.s[i]
            i += 1
            if ch == '\\':
                i += 1
            elif ch == '[':
                bracket = True
            elif ch == ']':
                bracket = False
            elif ch == '/' and not bracket:
                while i < len(self.s) and self.s[i].isalpha():
                    i += 1
                return i
            elif ch in '\r\n':
                break
        raise ValueError(f'{self.tr.source}: 正则没有结束 {self.s[at:at+40]}')

    def scan(self, i=0, nested=False):
        s, js = self.s, self.kind == 'js'
        start, stack, depth = i, [], 0
        expr, prev, out = True, '', []
        while i < len(s):
            c = s[i]
            if c.isspace():
                i += 1
                continue
            if self.kind == 'x' and s.startswith('\\\\', i):
                end = s.find('\n', i)
                i += 2
                end = len(s) if end < 0 else end
                out.extend((s[start:i], self.tr.lookup(s[i:end])))
                start = i = end
                continue
            if s.startswith('//', i):
                end = s.find('\n', i)
                i = len(s) if end < 0 else end+1
                continue
            if s.startswith('/*', i):
                i = s.index('*/', i+2)+2
                continue
            if js and c == '/' and expr:
                i, prev, expr = self.regex(i), '/', False
                continue
            if self.kind == 'rust' and c == 'r' and (raw := re.match(r'r(#*)"', s[i:])):
                stop = '"' + raw[1]
                i = s.index(stop, i + len(raw[0])) + len(stop)
                continue
            if self.kind == 'rust' and c == "'" and re.match(r"'\w+\b(?!')", s[i:]):
                i += 1  # 生命周期
                continue
            if c in ('"', "'") or js and c == '`':
                q = '"""' if self.kind == 'x' and s.startswith('"""', i) else c
                change = self.kind != 'x' or c != "'"
                if self.kind == 'rust':
                    change = re.search(r'\bt!\s*\(\s*$', s[:i])
                out.append(s[start:i])
                value, start = self.string(i, q, change)
                out.append(value)
                i, prev, expr = start, q, False
                continue
            if c.isalnum() or c in '_$':
                j = i+1
                while j < len(s) and (s[j].isalnum() or s[j] in '_$'):
                    j += 1
                prev = s[i:j]
                expr = prev in ('return', 'throw', 'case', 'typeof', 'void', 'yield', 'await', 'delete', 'in', 'of', 'instanceof', 'else', 'do')
                i = j
                continue
            if c == '(':
                stack.append(prev in ('if', 'while', 'for', 'with', 'catch', 'switch'))
                expr = True
            elif c == ')':
                expr = bool(stack and stack.pop())
            elif c == '{':
                depth += 1
                expr = True
            elif c == '}':
                if nested and not depth:
                    return ''.join(out)+s[start:i], i+1
                depth -= 1
                expr = False
            elif s.startswith(('++', '--'), i):
                i += 1
            else:
                expr = c not in '].'
            prev = c
            i += 1
        if nested:
            raise ValueError(f'{self.tr.source}: 插值没有结束')
        return ''.join(out)+s[start:], i


class Page(HTMLParser):
    def __init__(self, tr, src):
        super().__init__(convert_charrefs=False)
        self.tr, self.edits = tr, []
        self.lines = [0] + [m.end() for m in re.finditer('\n', src)]

    def at(self):
        line, col = self.getpos()
        return self.lines[line-1]+col

    def handle_data(self, data):
        if HAN.search(data):
            key = data.strip()
            a = self.at()+data.index(key)
            self.edits.append((a, a+len(key), escape(self.tr.lookup(key), quote=False)))

    def handle_starttag(self, tag, attrs):
        src = self.get_starttag_text()
        for m in re.finditer(r'''([^\s=<>]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))''', src):
            name = m[1].lower()
            a,b = m.span(m.lastindex)
            key = unescape(src[a:b])
            if name == 'lang' and key == 'zh-CN':
                text = self.tr.lang
            elif not (HAN.search(key) or FULL.search(key)):
                continue
            elif name in ATTRS:
                text = escape(self.tr.lookup(key))
            else:
                self.tr.issues.append(f'{self.tr.source}: 未处理的属性 {name}={key}')
                continue
            self.edits.append((self.at()+a, self.at()+b, text))


def generate(tr):
    paths = sorted(p for p in UI.iterdir() if p.suffix in ('.js', '.html', '.css'))
    paths.append(ROOT/'ide/controller/dictation.js')
    for path in paths:
        tr.source = path.name
        src = path.read_text(encoding='utf-8')
        if path.suffix == '.html':
            src = tr.html(src)
        elif path.suffix == '.js':
            src = tr.code(src)
        yield path.name, src


PACKAGES = ('x', 'controller', 'recovery')


def generate_x(tr):
    for package in PACKAGES:
        folder = ROOT/'ide'/package
        for name in ('x.lock', 'x.pack'):
            yield package, name, (folder/name).read_text(encoding='utf-8')
        for path in sorted(folder.glob('*.x')):
            if not path.is_file() or path.name.endswith('_test.x'):
                continue
            tr.source = str(path)
            src = tr.code(path.read_text(encoding='utf-8'), 'x')
            if path.name == 'brief.x':
                src = src.replace('<html lang="zh">', f'<html lang="{tr.lang}">')
            yield package, path.name, src


def write_packages(lang, files):
    root = ROOT/'target'/f'ide-{lang}'
    for package in PACKAGES:
        folder = root/package
        folder.mkdir(parents=True, exist_ok=True)
        if folder.resolve() != ROOT.resolve()/'target'/f'ide-{lang}'/package:
            raise ValueError(f'拒绝写入重定向目录 {folder}')
        for old in folder.glob('*.x'):
            if old.is_file():
                old.unlink()
    for package, name, content in files:
        out = root/package/name
        if out.is_symlink():
            raise ValueError(f'拒绝写入链接 {out}')
        out.write_bytes(content.encode('utf-8'))


def command_issues(table):
    names = {}
    errors = []
    for key, text in sorted(table.items(), key=lambda pair: len(pair[0])):
        commands = ZH_COMMAND.findall(key.replace('\\n', '\n'))
        if not commands:
            continue
        translated = EN_COMMAND.findall(re.sub(r'\{[0-9]+\}/[a-zA-Z0-9_./-]+', '', text.replace('\\n', '\n')))
        if len(commands) != len(translated):
            errors.append('命令数量不一致 ' + key)
            continue
        for zh, en in zip(commands, translated):
            if names.setdefault(zh, en) != en:
                errors.append(f'{zh} 应写成 {names[zh]}，实际是 {en}：{key}')
    return errors


def run(command, lang, dest):
    path = ROOT / f'ide/text/{lang}.json'
    table = json.loads(path.read_text(encoding='utf-8')) if path.exists() else {}
    tr = Translate(lang, table)
    files = dict(generate(tr))
    for folder in [ROOT/'ide/desktop/src', *(ROOT/'ide/desktop').glob('*/src')]:
        for rust in folder.rglob('*.rs'):
            tr.source = str(rust)
            tr.code(rust.read_text(encoding='utf-8'), 'rust')
    packages = list(generate_x(tr))
    for key in sorted(tr.keys - table.keys()):
        tr.issues.append('缺译 ' + key)
    for key in sorted(table.keys() - tr.keys):
        tr.issues.append('多余 ' + key)
    tr.issues.extend(command_issues(table))
    for key, text in table.items():
        if not text.strip() or HAN.search(text) or FULL.search(text):
            tr.issues.append('无效译文 ' + key)
    if command == 'check':
        folder = UI/lang
        for name, content in files.items():
            p = folder/name
            if not p.exists() or p.read_text(encoding='utf-8') != content:
                tr.issues.append('需要重新生成 ' + name)
            # 用同一个扫描器复查生成物。注释按原文保留。
            probe = Translate(lang, {})
            if name.endswith('.js'):
                probe.code(content)
            elif name.endswith('.html'):
                probe.html(content)
            if probe.keys or probe.issues or (name.endswith('.css') and HAN.search(content)):
                tr.issues.append('残留汉字 ' + name)
        for package, name, content in packages:
            if name.endswith('.x'):
                probe = Translate(lang, {})
                probe.code(content, 'x')
                if probe.keys or probe.issues:
                    tr.issues.append(f'未译文字或标点 {package}/{name}')
        if folder.exists():
            tr.issues.extend('多余文件 '+p.name for p in folder.iterdir() if p.name not in files)
    for issue in tr.issues:
        print(issue)
    if tr.issues:
        return 1
    if command == 'make':
        write_packages(lang, packages)
        dest.mkdir(exist_ok=True, parents=True)
        for name, content in files.items():
            (dest/name).write_bytes(content.encode('utf-8'))
    return 0


class ScanTests(unittest.TestCase):
    def setUp(self):
        self.tr = Translate('en', {'收起':'Collapse', '第 {1} 页，共 {2} 页':'{2} pages, page {1}',
                                   '型号{1}':'Model {1}', '说话':'Speak', '模型|model':'model'})

    def test_division_and_regular_expressions(self):
        src = r"""if (ok(a)) /['"{}]/.test('说话'); while (ok) /[/"']/.test(s);
const n = f(x) / 2 / y; /* "收起" */ const r = /x\/"y/; // '收起'
"""
        self.assertEqual(self.tr.code(src), src.replace('说话','Speak'))

    def test_template(self):
        src = """`第 ${f({key: '收起'}, /[}]/)} 页，共 ${`型号${b}`} 页`"""
        expected = """`${`Model ${b}`} pages, page ${f({key: 'Collapse'}, /[}]/)}`"""
        self.assertEqual(self.tr.code(src), expected)
        self.assertEqual(self.tr.code('`${a} + ${b}`'), '`${a} + ${b}`')

    def test_html(self):
        src = """<!-- 收起 --><p title='收起' data-text="说话"> 说话 </p>"""
        self.assertEqual(self.tr.html(src),"""<!-- 收起 --><p title='Collapse' data-text="Speak"> Speak </p>""")
        self.tr.html('<p data-action="说话">')
        self.assertIn('data-action', self.tr.issues[0])

    def test_other_sources(self):
        self.assertEqual(self.tr.code(r'"第 \{n} 页，共 \{total} 页"', 'x'), r'"\{total} pages, page \{n}"')
        self.assertEqual(self.tr.code('"""说话"""', 'x'), '"""Speak"""')
        self.assertEqual(self.tr.code('t!("收起"); let s = "收起";', 'rust'), 't!("Collapse"); let s = "收起";')

    def test_x_raw_and_char(self):
        raw = r"""    \\说话
    \\script "收起" \{n}
    '一' "zh-CN" // 说话
"""
        self.tr.table[r'script "收起" \{n}'] = r'script "Collapse" \{n}'
        self.assertEqual(self.tr.code(raw, 'x'), raw.replace('说话', 'Speak', 1).replace('收起', 'Collapse').replace('zh-CN','en'))
        self.assertNotIn('一', self.tr.keys)

    def test_paths(self):
        tr = Translate('en', json.loads((ROOT/'ide/text/en.json').read_text(encoding='utf-8')))
        for name, begin, end, terms in [
            ('agent', '    fn access_plan(', '        if not file_ok(path)', ['密钥', '密码', '口令']),
            ('library', 'fn shelf_folder(', '\n}', ['软件']),
        ]:
            body = (ROOT/f'ide/x/{name}.x').read_text(encoding='utf-8').split(begin, 1)[1].split(end, 1)[0]
            self.assertEqual(tr.code(body, 'x'), body)
            for word in terms:
                self.assertIn(''.join(r'\u{%x}' % ord(c) for c in word), body)

    def test_phases_and_tools(self):
        tr = Translate('en', json.loads((ROOT/'ide/text/en.json').read_text(encoding='utf-8')))
        agent = (ROOT/'ide/x/agent.x').read_text(encoding='utf-8')
        for src, prefix in [(agent, '第 '), (tr.code(agent, 'x'), 'Round ')]:
            self.assertIn(r'phase.starts_with("\u{7b2c} ") or phase.starts_with("Round ")', src)
            lines = re.findall(r'set phase = copy\("([^"]*\\\{(?:rounds|turn)\}[^"]*)"', src)
            self.assertTrue(lines)
            for line in lines:
                self.assertTrue(line.startswith(prefix), line)

        def signatures(src):
            return re.findall(r'^\s*\\\\(\w+)\|[^|\n]*\|([^|\n]*)$', src, re.M)
        tools = (ROOT/'ide/x/dispatch.x').read_text(encoding='utf-8')
        self.assertTrue(signatures(tools))
        self.assertEqual(signatures(tools), signatures(tr.code(tools, 'x')))

    def test_commands(self):
        table = {'/撤回': '/undo', '请 /撤回 或 /打开 项目': 'Try /undo or /open demo', '先 /打开': 'First /open'}
        self.assertEqual(command_issues(table), [])
        table['先 /打开'] = 'First /open-app'
        self.assertTrue(command_issues(table))
        table['请 /撤回 或 /打开 项目'] = 'Try /undo-more or /open-app demo'
        self.assertTrue(command_issues(table))

    def test_punctuation(self):
        self.tr.code(r"""// （）
const s = "（file）";""")
        self.assertIn('（file）', self.tr.keys)
        self.assertNotIn('（）', self.tr.keys)

    def test_slots(self):
        self.tr.table['型号{1}'] = 'Model {2}'
        self.tr.code('`型号${x}`')
        self.assertTrue(self.tr.issues)

    def test_model_commands(self):
        src = (UI/'main.js').read_text(encoding='utf-8')
        pattern = re.search(r"const modelNames = '([^']+)';", src)[1]
        self.assertEqual(pattern, '模型|model')
        self.assertIn(r"new RegExp('^/(' + modelNames + ')(?=\\s|$)')", src)
        for line in ['/模型','/模型 a','/model','/model\tx','/模型A','/models','/Model','/设置']:
            old = re.match(r'^/(模型|model)(?:\s|$)', line)
            value = re.match('^/(' + pattern + r')(?=\s|$)', line)
            self.assertEqual(bool(value), bool(old))
            if old:
                self.assertEqual(line[value.end():].strip(), line[old.end():].strip())


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('command', choices=['scan','check','make','test'])
    parser.add_argument('dest', nargs='?', type=Path)
    parser.add_argument('--lang', default='en')
    args = parser.parse_args()
    if args.command == 'test':
        unittest.main(argv=[sys.argv[0]])
    if args.command == 'make' and args.dest is None:
        args.dest = UI/args.lang
    if not re.fullmatch('[a-z]+(?:-[A-Za-z]+)*', args.lang):
        parser.error('语言代号无效')
    sys.exit(run(args.command, args.lang, args.dest))
