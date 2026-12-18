/**
 * Zero-dependency spec-compliant LG webOS `.ipk` packager (GNU `ar` + ustar `tar.gz`).
 * Compatible with LG webOS 4.5+ (2019) through webOS 23+ (2023+).
 */
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const appInfo = JSON.parse(fs.readFileSync(path.join(__dirname, 'appinfo.json'), 'utf8'));
const PKG_ID = appInfo.id;
const VERSION = appInfo.version;
const OUT_DIR = path.join(__dirname, 'dist');
fs.mkdirSync(OUT_DIR, { recursive: true });

function tarHeader(name, size, mode, isDir = false) {
  const buf = Buffer.alloc(512, 0);
  const writeStr = (str, offset, len) => Buffer.from(str, 'utf8').copy(buf, offset, 0, len);
  const writeOct = (num, offset, len) => {
    const s = num.toString(8).padStart(len - 1, '0') + '\0';
    writeStr(s, offset, len);
  };
  writeStr(name, 0, 100);
  writeOct(mode, 100, 8);
  writeOct(0, 108, 8); // uid
  writeOct(0, 116, 8); // gid
  writeOct(isDir ? 0 : size, 124, 12);
  writeOct(Math.floor(Date.now() / 1000), 136, 12);
  buf.fill(0x20, 148, 156); // checksum placeholder
  buf[156] = isDir ? 0x35 : 0x30; // '5' dir, '0' file
  writeStr('ustar', 257, 6);
  writeStr('00', 263, 2);
  writeStr('root', 265, 32);
  writeStr('root', 297, 32);

  let sum = 0;
  for (let i = 0; i < 512; i++) sum += buf[i];
  const chk = sum.toString(8).padStart(6, '0') + '\0 ';
  writeStr(chk, 148, 8);
  return buf;
}

function buildTarGz(entries) {
  const chunks = [];
  for (const e of entries) {
    if (e.isDir) {
      chunks.push(tarHeader(e.name, 0, 0o755, true));
    } else {
      chunks.push(tarHeader(e.name, e.data.length, e.mode ?? 0o644, false));
      chunks.push(e.data);
      const pad = (512 - (e.data.length % 512)) % 512;
      if (pad > 0) chunks.push(Buffer.alloc(pad, 0));
    }
  }
  chunks.push(Buffer.alloc(1024, 0)); // EOF two 512-byte zero blocks
  return zlib.gzipSync(Buffer.concat(chunks), { level: 9 });
}

function arEntry(name, data) {
  const header =
    name.padEnd(16, ' ') +
    String(Math.floor(Date.now() / 1000)).padEnd(12, ' ') +
    '0'.padEnd(6, ' ') +
    '0'.padEnd(6, ' ') +
    '100644'.padEnd(8, ' ') +
    String(data.length).padEnd(10, ' ') +
    '`\n';
  const hBuf = Buffer.from(header, 'ascii');
  if (hBuf.length !== 60) throw new Error(`Bad ar header length: ${hBuf.length}`);
  const pad = data.length % 2 === 1 ? Buffer.from('\n', 'ascii') : Buffer.alloc(0);
  return Buffer.concat([hBuf, data, pad]);
}

const appFiles = ['appinfo.json', 'index.html', 'icon-80.png', 'icon-130.png'];
let totalBytes = 0;
const appPrefix = `./usr/palm/applications/${PKG_ID}/`;
const dataEntries = [
  { name: './usr/', isDir: true },
  { name: './usr/palm/', isDir: true },
  { name: './usr/palm/applications/', isDir: true },
  { name: appPrefix, isDir: true },
];

for (const fname of appFiles) {
  const full = path.join(__dirname, fname);
  if (!fs.existsSync(full)) {
    throw new Error(`Missing required webOS asset: ${full}`);
  }
  const data = fs.readFileSync(full);
  totalBytes += data.length;
  dataEntries.push({ name: `${appPrefix}${fname}`, data, mode: 0o644 });
}

const controlText = [
  `Package: ${PKG_ID}`,
  `Version: ${VERSION}`,
  `Section: misc`,
  `Priority: optional`,
  `Architecture: all`,
  `Installed-Size: ${Math.max(1, Math.ceil(totalBytes / 1024))}`,
  `Maintainer: LHMC <local@lhmc.lan>`,
  `Description: ${appInfo.appDescription}`,
  `webOS-Package-Format-Version: 2`,
  `webOS-Packager-Version: 1.0.0`,
  '',
].join('\n');

const debianBinary = Buffer.from('2.0\n', 'ascii');
const controlTarGz = buildTarGz([{ name: './control', data: Buffer.from(controlText, 'utf8'), mode: 0o644 }]);
const dataTarGz = buildTarGz(dataEntries);

const ipkBuf = Buffer.concat([
  Buffer.from('!<arch>\n', 'ascii'),
  arEntry('debian-binary', debianBinary),
  arEntry('control.tar.gz', controlTarGz),
  arEntry('data.tar.gz', dataTarGz),
]);

const outFile = path.join(OUT_DIR, `${PKG_ID}_${VERSION}_all.ipk`);
fs.writeFileSync(outFile, ipkBuf);
console.log(`Built LG webOS IPK: ${outFile} (${ipkBuf.length} bytes)`);
