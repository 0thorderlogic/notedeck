#!/usr/bin/env bash
# Vendor a pinned KaTeX into ui/vendor/katex/ (checked into git).
# katex.inline.css embeds the woff2 fonts as data: URIs, because Markdown
# preview frames have an opaque origin and can't fetch cross-origin fonts.
set -euo pipefail
VERSION="0.19.1"
INTEGRITY="sha512-jG8uKntjSEcm2EpQOh0XturpPuuC9r3Sq5HLHdsFdWZT27E672SF19QEi+of0/YeOy15lDgRhKvr5614uRrEfA=="
cd "$(dirname "$0")/.."
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
curl -fsSL --retry 3 -o "$TMP/katex.tgz" "https://registry.npmjs.org/katex/-/katex-$VERSION.tgz"
ACTUAL="sha512-$(openssl dgst -sha512 -binary "$TMP/katex.tgz" | base64 -w0)"
[ "$ACTUAL" = "$INTEGRITY" ] || { echo "Integrity mismatch for katex-$VERSION.tgz" >&2; exit 1; }
tar -xzf "$TMP/katex.tgz" -C "$TMP"
OUT=ui/vendor/katex
rm -rf "$OUT" && mkdir -p "$OUT"
cp "$TMP/package/dist/katex.min.js" "$OUT/"
cp "$TMP/package/LICENSE" "$OUT/LICENSE"
python3 -I - "$TMP/package/dist" "$OUT/katex.inline.css" <<'PY'
import base64, re, sys, pathlib
dist, out = pathlib.Path(sys.argv[1]), sys.argv[2]
css = (dist / "katex.min.css").read_text()
def inline(m):
    name = m.group(1)
    data = base64.b64encode((dist / "fonts" / f"{name}.woff2").read_bytes()).decode()
    return f'src:url(data:font/woff2;base64,{data}) format("woff2")'
css, n = re.subn(r'src:url\(fonts/([A-Za-z0-9_-]+)\.woff2\) format\("woff2"\)(?:,url\([^)]*\) format\("[a-z]+"\))*', inline, css)
assert n > 10 and "url(fonts/" not in css, n
pathlib.Path(out).write_text(css)
print(f"inlined {n} fonts")
PY
echo "$VERSION" > "$OUT/VERSION"
ls -la "$OUT"
