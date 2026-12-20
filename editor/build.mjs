import esbuild from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.resolve(__dirname, '../ui/vendor');
fs.mkdirSync(outDir, { recursive: true });

await esbuild.build({
  entryPoints: [path.resolve(__dirname, 'src/index.js')],
  bundle: true,
  minify: true,
  sourcemap: false,
  format: 'iife',
  globalName: 'NoteDeckEditor',
  target: ['es2020'],
  outfile: path.join(outDir, 'editor-bundle.js'),
  banner: {
    js: '/* NoteDeckEditor bundle (CodeMirror 6) - self-hosted, no CDN requests */',
  },
  footer: {
    js: 'if(typeof window!=="undefined"){window.NoteDeckEditor=NoteDeckEditor;}',
  },
});

await esbuild.build({
  entryPoints: [path.resolve(__dirname, 'src/editor.css')],
  bundle: true,
  minify: true,
  sourcemap: false,
  outfile: path.join(outDir, 'editor-bundle.css'),
});

const jsSize = fs.statSync(path.join(outDir, 'editor-bundle.js')).size;
const cssSize = fs.statSync(path.join(outDir, 'editor-bundle.css')).size;
console.log(`Built ui/vendor/editor-bundle.js (${jsSize} bytes)`);
console.log(`Built ui/vendor/editor-bundle.css (${cssSize} bytes)`);
