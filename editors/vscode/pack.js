// 打包成 .vsix：node editors/vscode/pack.js [输出文件]。不需要下载 vsce，.vsix 就是一个 zip。
'use strict';

const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const here = __dirname;
const pkg = JSON.parse(fs.readFileSync(path.join(here, 'package.json'), 'utf8'));
const out = path.resolve(process.argv[2] || path.join(here, '../../target', `${pkg.name}-${pkg.version}.vsix`));

const files = [
    'package.json',
    'extension.js',
    'client.js',
    'language-configuration.json',
    'pack-language-configuration.json',
    'syntaxes/x.tmLanguage.json',
    'syntaxes/x-pack.tmLanguage.json',
    'README.md',
];

const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

const manifest = `<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="zh-CN" Id="${pkg.name}" Version="${pkg.version}" Publisher="${pkg.publisher}" />
    <DisplayName>${esc(pkg.displayName)}</DisplayName>
    <Description xml:space="preserve">${esc(pkg.description)}</Description>
    <License>extension/LICENSE.txt</License>
    <Categories>${esc(pkg.categories.join(','))}</Categories>
    <Properties>
      <Property Id="Microsoft.VisualStudio.Code.Engine" Value="${esc(pkg.engines.vscode)}" />
    </Properties>
  </Metadata>
  <Installation><InstallationTarget Id="Microsoft.VisualStudio.Code" /></Installation>
  <Dependencies />
  <Assets>
    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE.txt" Addressable="true" />
  </Assets>
</PackageManifest>
`;

const types = `<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="json" ContentType="application/json" /><Default Extension="js" ContentType="application/javascript" /><Default Extension="md" ContentType="text/markdown" /><Default Extension="txt" ContentType="text/plain" /><Default Extension="vsixmanifest" ContentType="text/xml" /></Types>
`;

const entries = [
    ['extension.vsixmanifest', Buffer.from(manifest)],
    ['[Content_Types].xml', Buffer.from(types)],
    ...files.map((f) => [`extension/${f}`, fs.readFileSync(path.join(here, f))]),
    ['extension/LICENSE.txt', fs.readFileSync(path.join(here, '../../LICENSE'))],
];

// zip：每个文件一段本地头加数据，最后是目录。时间写成固定值，同样的内容打出同样的包。
const parts = [];
const dir = [];
let offset = 0;
for (const [name, data] of entries) {
    const n = Buffer.from(name);
    const packed = zlib.deflateRawSync(data, { level: 9 });
    const head = Buffer.alloc(26);
    head.writeUInt16LE(20, 0); // 解压需要的版本
    head.writeUInt16LE(0x0800, 2); // 文件名是 UTF-8
    head.writeUInt16LE(8, 4); // deflate
    head.writeUInt16LE(0, 6);
    head.writeUInt16LE(0x5a21, 8); // 2025-01-01
    head.writeUInt32LE(zlib.crc32(data), 10);
    head.writeUInt32LE(packed.length, 14);
    head.writeUInt32LE(data.length, 18);
    head.writeUInt16LE(n.length, 22);
    parts.push(Buffer.from('PK\x03\x04', 'latin1'), head, n, packed);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(offset, 10);
    dir.push(Buffer.from('PK\x01\x02\x14\x00', 'latin1'), head, tail, n);
    offset += 30 + n.length + packed.length;
}
const central = Buffer.concat(dir);
const end = Buffer.alloc(18);
end.writeUInt16LE(entries.length, 4);
end.writeUInt16LE(entries.length, 6);
end.writeUInt32LE(central.length, 8);
end.writeUInt32LE(offset, 12);
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, Buffer.concat([...parts, central, Buffer.from('PK\x05\x06', 'latin1'), end]));
console.log(out);
