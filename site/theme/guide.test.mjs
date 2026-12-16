// Run with node --test theme/guide.test.mjs after building the guide.
import assert from 'node:assert/strict'
import { readFile, readdir } from 'node:fs/promises'
import { test } from 'node:test'
import { spawnSync } from 'node:child_process'
import { cpSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

for (const lang of ['en', 'ja']) {
  const root = new URL(`../dist/${lang}/`, import.meta.url)

  test(`${lang} home has a heading and lets the reader start each video`, async () => {
    const html = await readFile(new URL('index.html', root), 'utf8')
    assert.match(html, /<main>[\s\S]*<h1\b[^>]*>.*ASTAROT.*<\/h1>/)
    const videos = html.match(/<video\b[^>]*>/g)
    assert.ok(videos?.length)
    for (const video of videos) {
      assert.match(video, /\bcontrols\b/)
      assert.match(video, /\bposter=/)
      assert.doesNotMatch(video, /\bautoplay\b/i)
    }
  })

  test(`${lang} pages link to published translations and identify their own URL`, async () => {
    for (const file of await readdir(root, { recursive: true })) {
      if (!file.endsWith('.html')) continue
      const html = await readFile(new URL(file, root), 'utf8')
      assert.doesNotMatch(html, /<a\b[^>]*hreflang="mul"/, file)
      const path = file.replaceAll('\\', '/').replace(/index\.html$/, '').replace(/\.html$/, '')
      const url = `https://kein5.github.io/astarot/${lang}/${path}`
      assert.ok(html.includes(`rel="canonical" href="${url}"`), file)
      assert.match(html, /<meta name="description" content="[^"]+"/, file)
    }
  })
}

test('the anchor checker reports missing headings after a query string', (t) => {
  const dist = mkdtempSync(join(tmpdir(), 'guide-anchors-'))
  t.after(() => rmSync(dist, { recursive: true, force: true }))
  for (const lang of ['en', 'ja']) {
    cpSync(new URL(`../dist/${lang}/`, import.meta.url), join(dist, lang), { recursive: true })
  }
  writeFileSync(join(dist, 'query.html'), `
    <a href="?from=help#missing-local">Local</a>
    <a href="/astarot/ja/guide/custom-models?from=help#missing-model">Model</a>
    <a href="/astarot/en/guide/custom-models?from=help#tts">Speech</a>
  `)
  const checker = fileURLToPath(new URL('../../tools/check_site_anchors.mjs', import.meta.url))
  const result = spawnSync(process.execPath, [checker, dist], { encoding: 'utf8' })
  assert.equal(result.status, 1, result.stdout)
  assert.match(result.stderr, /#missing-local .*query\.html/)
  assert.match(result.stderr, /#missing-model .*ja\/guide\/custom-models\.html/)
  assert.doesNotMatch(result.stderr, /#tts/)
})
