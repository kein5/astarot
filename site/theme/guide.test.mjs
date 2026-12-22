// Run with node --test theme/guide.test.mjs after building the guide.
import assert from 'node:assert/strict'
import { access, readFile, readdir } from 'node:fs/promises'
import { test } from 'node:test'
import { spawnSync } from 'node:child_process'
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const site = 'https://kein5.github.io/astarot/'

// Compare text within each rendered paragraph, row or list item. Keep inline
// elements from joining the end of one word to the start of another.
function guideLines(html) {
  const blocks = html.matchAll(/<(p|tr|li)\b[^>]*>[\s\S]*?<\/\1>/g)
  return Array.from(blocks, ([block]) => Array.from(block.matchAll(/>([^<>]+)</g), m => m[1]).join(' '))
}

// Split a rendered page at its headings. The notice is the block quote right
// under the heading, which names the version the section is for.
function guideSections(html) {
  const text = block => Array.from(block.matchAll(/>([^<>]+)</g), m => m[1]).join(' ').replace(/\s+/g, ' ').trim()
  return html.split(/(?=<h[1-6]\b)/).filter(part => /^<h[1-6]\b/.test(part)).map((section) => {
    const [heading] = section.match(/^<h[1-6]\b[\s\S]*?<\/h[1-6]>/)
    const notice = section.slice(heading.length).match(/^\s*(<blockquote\b[\s\S]*?<\/blockquote>)/)?.[1] ?? ''
    return { heading: text(heading.replace(/<a\b[\s\S]*?<\/a>/, '')), notice: text(notice), lines: guideLines(section) }
  })
}

test('guide sections keep the heading apart from the notice under it', () => {
  const html = '<h2 id="a"><a href="#a">#</a>One (beta)</h2><blockquote><p><strong>Beta</strong>0.10.0</p></blockquote><p>two</p><h3>Three</h3><p>four</p>'
  assert.deepEqual(guideSections(html), [
    { heading: 'One (beta)', notice: 'Beta 0.10.0', lines: ['Beta 0.10.0', 'two'] },
    { heading: 'Three', notice: '', lines: ['four'] },
  ])
})

test('guide text keeps inline labels and table cells separate', () => {
  const html = '<p>one<strong>two</strong>three</p><tr><td>four</td><td>five</td></tr><li>six</li>'
  assert.deepEqual(guideLines(html), ['one two three', 'four five', 'six'])
})

for (const lang of ['en', 'ja']) {
  const root = new URL(`../dist/${lang}/`, import.meta.url)

  test(`${lang} home has a heading and lets the reader start each video`, async () => {
    const html = await readFile(new URL('index.html', root), 'utf8')
    assert.match(html, /<main>[\s\S]*<h1\b[^>]*>.*ASTAROT.*<\/h1>/)
    const videos = html.match(/<video\b[^>]*>/g)
    assert.ok(videos?.length)
    const labels = new Set()
    const sources = new Set()
    for (const video of videos) {
      assert.match(video, /\spreload="none"/, video)
      const label = video.match(/\saria-label="([^"]*)"/)?.[1].trim()
      assert.ok(label, `Missing video label in ${video}`)
      assert.ok(!labels.has(label), `Duplicate video label: ${label}`)
      labels.add(label)
      const attributes = video.replace(/"[^"]*"|'[^']*'/g, '')
      assert.match(attributes, /\scontrols(?=[\s=>])/i, video)
      const source = video.match(/\ssrc="\/astarot\/(motion\/[^"]+\.mp4)"/)?.[1]
      const poster = video.match(/\sposter="\/astarot\/([^"]+)"/)?.[1]
      assert.ok(source, video)
      assert.equal(poster, source.replace(/\.mp4$/, '.webp'), video)
      assert.ok(!sources.has(source), `Duplicate video source: ${source}`)
      sources.add(source)
      for (const [attribute, path] of [['src', source], ['poster', poster]]) {
        assert.ok(path.startsWith(`motion/${lang}/`), `${lang} home: ${attribute}=${path}`)
        assert.ok((await readFile(new URL(`../${path}`, root))).length, path)
      }
      assert.doesNotMatch(attributes, /\sautoplay(?=[\s=>])/i, video)
    }
  })

  test(`${lang} mute instructions distinguish 0.8.0 from the beta`, async () => {
    const beta = lang === 'en' ? /\bbeta\b/i : /ベータ/
    const legacy = lang === 'en' ? /top of the main screen/i : /メイン画面の上/
    const current = lang === 'en' ? /bottom bar/i : /下部バー/
    for (const file of ['guide/windows-audio', 'guide/troubleshooting', 'features/quick-chat', 'features/tts']) {
      const html = await readFile(new URL(`${file}.html`, root), 'utf8')
      const lines = guideLines(html)
      if (file === 'features/quick-chat') {
        assert.ok(lines.some(line => beta.test(line) && current.test(line)), file)
      } else {
        const sections = guideSections(html).filter(section => section.lines.some(line => current.test(line)))
        assert.ok(sections.length, file)
        for (const { heading, notice } of sections) {
          assert.match(heading, lang === 'en' ? /\(beta\)$/ : /（ベータ）$/, file)
          assert.match(notice, lang === 'en' ? /^Beta\b.*0\.10\.0/ : /^ベータ.*0\.10\.0/, `${file}: ${heading}`)
        }
      }
      const old = lines.find(line => legacy.test(line) && /mute|ミュート/i.test(line))
      assert.ok(old, file)
      if (file === 'guide/windows-audio') {
        assert.match(old, /0\.8\.0/)
        assert.match(old, lang === 'en' ? /unrecognized cables/i : /仮想ケーブルと判定できない/)
      }
      if (file === 'guide/troubleshooting') assert.ok(lines.some(line => line.startsWith('0.8.0')), file)
    }
  })

  test(`${lang} pages identify their URL, link to translations and describe screenshots`, async () => {
    const other = lang === 'en' ? 'ja' : 'en'
    for (const file of await readdir(root, { recursive: true })) {
      if (!file.endsWith('.html')) continue
      const html = await readFile(new URL(file, root), 'utf8')
      assert.equal(html.match(/<html\b[^>]*\slang="([^"]*)"/i)?.[1], lang, file)
      assert.doesNotMatch(html, /<a\b[^>]*hreflang="mul"/, file)
      for (const [image, path] of html.matchAll(/<img\b[^>]*\ssrc="\/astarot\/(screenshots\/[^"]+)"[^>]*>/g)) {
        assert.ok((await readFile(new URL(`../${path}`, root))).length, `${file}: ${path}`)
        assert.ok(image.match(/\salt="([^"]*)"/)?.[1].trim(), `${file}: ${image}`)
        assert.equal(image.match(/\ssrc="\/astarot\/screenshots\/([^/"]+)\//)?.[1], lang, `${file}: ${image}`)
      }
      const relative = file.replaceAll('\\', '/')
      await access(new URL(`../${other}/${relative}`, root))
      const path = relative.replace(/index\.html$/, '').replace(/\.html$/, '')
      const url = `${site}${lang}/${path}`
      assert.ok(
        html.includes(`rel="alternate" hreflang="${lang}" href="${url}"`),
        `${url} should link to itself for ${lang}`,
      )
      const alternate = `${site}${other}/${path}`
      assert.ok(html.includes(`rel="alternate" hreflang="x-default" href="${site}"`), file)
      assert.ok(
        html.includes(`rel="alternate" hreflang="${other}" href="${alternate}"`),
        `${url} should link to ${alternate}`,
      )
      const translations = html.match(new RegExp(`<link rel="alternate" hreflang="${other}"`, 'g'))
      assert.equal(translations?.length, 1, `${url} should have one ${other} translation link`)
      assert.ok(html.includes(`rel="canonical" href="${url}"`), file)
      assert.equal(html.match(/<link\b[^>]*\srel="canonical"/g)?.length, 1, url)
      assert.equal(html.match(/<meta\b[^>]*\sname="description"/gi)?.length, 1, url)
      const description = html.match(/<meta name="description" content="([^"]*)"/)?.[1]
      assert.ok(description?.trim(), `${file} has no description`)
      assert.equal(html.match(/<h1(?=[\s>])/gi)?.length ?? 0, 1, `${lang}/${file} must have one h1`)
    }
  })

  test(`${lang} pages have distinct titles`, async () => {
    const titles = new Map()
    for (const file of await readdir(root, { recursive: true })) {
      if (!file.endsWith('.html')) continue
      const html = await readFile(new URL(file, root), 'utf8')
      const head = html.split('</head>', 1)[0]
      const matches = [...head.matchAll(/<title(?:\s[^>]*)?>([^<]*)<\/title>/gi)]
      assert.equal(matches.length, 1, file)
      const title = matches[0][1].trim()
      assert.ok(title, `${file} has no title`)
      assert.ok(!titles.has(title), `${file} and ${titles.get(title)} share the title "${title}"`)
      titles.set(title, file)
    }
  })
}

test('the language picker links each language to its guide without JavaScript', async () => {
  const html = await readFile(new URL('../dist/index.html', import.meta.url), 'utf8')
  const links = html.match(/<a\b[^>]*>/g) ?? []
  for (const lang of ['en', 'ja']) {
    const link = links.find(tag => tag.includes(` lang="${lang}"`))
    assert.equal(link?.match(/\shref="([^"]*)"/)?.[1], `/astarot/${lang}/`, lang)
  }
})

test('the anchor checker checks full heading IDs after a query string or encoded path', (t) => {
  const dist = mkdtempSync(join(tmpdir(), 'guide-anchors-'))
  t.after(() => rmSync(dist, { recursive: true, force: true }))
  for (const lang of ['en', 'ja']) {
    cpSync(new URL(`../dist/${lang}/`, import.meta.url), join(dist, lang), { recursive: true })
  }
  writeFileSync(join(dist, 'query.html'), `
    <h2 id="example#part">Example</h2>
    <a href="?from=help#example#part">Example</a>
    <a href="?from=help#missing-local">Local</a>
    <a href="/astarot/ja/guide/custom-models?from=help#missing-model">Model</a>
    <a href="/astarot/en/guide/custom-models?from=help#tts">Speech</a>
    <a href="/astarot/en/guide/custom-models?from=help#tts#missing">Missing</a>
    <a href="bad%ZZ#ignored">Malformed path</a>
    <a href="/astarot/ja/guide/custom%2Dmodels#missing-encoded">Encoded path</a>
    <a href="/astarot/en/guide/custom%2Dmodels#asr">Speech recognition</a>
  `)
  const checker = fileURLToPath(new URL('../../tools/check_site_anchors.mjs', import.meta.url))
  const result = spawnSync(process.execPath, [checker, dist], { encoding: 'utf8' })
  assert.equal(result.status, 1, result.stdout)
  assert.match(result.stderr, /#missing-local .*query\.html/)
  assert.match(result.stderr, /#missing-model .*ja\/guide\/custom-models\.html/)
  assert.match(result.stderr, /#missing-encoded .*ja\/guide\/custom-models\.html/)
  assert.match(result.stderr, /#tts#missing .*en\/guide\/custom-models\.html/)
  assert.doesNotMatch(result.stderr, /#tts |#example|#asr/)
})

test('the manual checker accepts mixed-case tags and rejects a changed redirect without running it', async (t) => {
  const dist = mkdtempSync(join(tmpdir(), 'manual-redirect-'))
  t.after(() => rmSync(dist, { recursive: true, force: true }))
  for (const dir of ['manual', 'en', 'ja']) {
    cpSync(new URL(`../dist/${dir}/`, import.meta.url), join(dist, dir), { recursive: true })
  }
  mkdirSync(join(dist, 'static'))
  const file = join(dist, 'manual/install.html')
  const html = (await readFile(file, 'utf8')).replace('<script>', '<SCRIPT>').replace('</script>', '</ScRiPt >')
  const checker = fileURLToPath(new URL('../../tools/check_site_manual.mjs', import.meta.url))
  const check = () => spawnSync(process.execPath, [checker, dist], { encoding: 'utf8' })
  writeFileSync(file, html)
  const valid = check()
  assert.equal(valid.status, 0, valid.stderr)
  writeFileSync(file, html.replace('<SCRIPT>', '<SCRIPT>throw new Error("unexpected execution");'))
  const changed = check()
  assert.equal(changed.status, 1)
  assert.match(changed.stderr, /manual\/install: missing or changed redirect script/)
  assert.doesNotMatch(changed.stderr, /unexpected execution/)
})
