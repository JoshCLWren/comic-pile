import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { indexableRoutes, ROUTE_SEO_TABLE } from '../src/seo/routeSeo.ts'
import {
  DEFAULT_OUT_DIR,
  DEFAULT_PRODUCTION_ORIGIN,
  escapeXml,
  EXTRA_ROBOTS_DISALLOWS,
  generateRobotsTxt,
  generateSitemapXml,
  resolveProductionOrigin,
  robotsDisallowPrefix,
  writeArtifacts,
} from './generate-sitemap.mjs'

const SITEMAP_LOCATION = /<loc>([^<]*)<\/loc>/g

function locationsIn(xml) {
  return Array.from(xml.matchAll(SITEMAP_LOCATION), (match) => match[1])
}

function robotsRules(text) {
  return text
    .split('\n')
    .map((line) => /^(Allow|Disallow):\s*(\S+)\s*$/.exec(line.trim()))
    .filter(Boolean)
    .map((match) => ({ type: match[1].toLowerCase(), pattern: match[2] }))
}

function isDisallowed(path, rules) {
  let winner = null
  for (const rule of rules) {
    if (!path.startsWith(rule.pattern)) continue
    if (
      winner === null ||
      rule.pattern.length > winner.pattern.length ||
      (rule.pattern.length === winner.pattern.length && rule.type === 'allow')
    ) {
      winner = rule
    }
  }
  return winner?.type === 'disallow'
}

test('sitemap lists exactly the canonical public-indexable routes', () => {
  const entries = indexableRoutes()
  const xml = generateSitemapXml(entries, DEFAULT_PRODUCTION_ORIGIN)

  assert.deepEqual(
    locationsIn(xml),
    entries.map((entry) => `${DEFAULT_PRODUCTION_ORIGIN}${entry.canonicalPath}`),
  )
  assert.ok(locationsIn(xml).includes(`${DEFAULT_PRODUCTION_ORIGIN}/`))
  assert.ok(xml.startsWith('<?xml version="1.0" encoding="UTF-8"?>\n'))
  assert.ok(xml.includes('xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"'))
})

test('no private or public-noindex route leaks into the sitemap', () => {
  const xml = generateSitemapXml(indexableRoutes(), DEFAULT_PRODUCTION_ORIGIN)

  for (const entry of ROUTE_SEO_TABLE) {
    if (entry.visibility === 'public-indexable') continue
    const concretePath = entry.pattern.replace(/:[^/]+/, 'sample')
    const location = `${DEFAULT_PRODUCTION_ORIGIN}${concretePath}`
    assert.ok(!xml.includes(location), `${entry.visibility} route ${concretePath} must be absent`)
  }
})

test('an indexable route without a canonical path fails generation', () => {
  const malformed = [
    { pattern: '/pricing', visibility: 'public-indexable', canonicalPath: null, title: '', description: '' },
  ]

  assert.throws(
    () => generateSitemapXml(malformed, DEFAULT_PRODUCTION_ORIGIN),
    /has no canonicalPath/,
  )
})

test('resolveProductionOrigin falls back to the canonical production origin', () => {
  assert.equal(resolveProductionOrigin({}), DEFAULT_PRODUCTION_ORIGIN)
  assert.equal(resolveProductionOrigin({ VITE_PRODUCTION_ORIGIN: '' }), DEFAULT_PRODUCTION_ORIGIN)
  assert.equal(resolveProductionOrigin({ VITE_PRODUCTION_ORIGIN: '   ' }), DEFAULT_PRODUCTION_ORIGIN)
  assert.equal(
    resolveProductionOrigin({ VITE_PRODUCTION_ORIGIN: 'https://stage.example.com/' }),
    'https://stage.example.com',
  )
})

test('resolveProductionOrigin rejects malformed overrides', () => {
  assert.throws(
    () => resolveProductionOrigin({ VITE_PRODUCTION_ORIGIN: 'comicpile.example.com' }),
    /absolute URL/,
  )
  assert.throws(
    () => resolveProductionOrigin({ VITE_PRODUCTION_ORIGIN: 'ftp://comicpile.example.com' }),
    /HTTP\(S\)/,
  )
  assert.throws(
    () => resolveProductionOrigin({ VITE_PRODUCTION_ORIGIN: 'https://comicpile.example.com/app' }),
    /origin only/,
  )
})

test('robots.txt is generated from the route declarations at the canonical origin', () => {
  const generated = generateRobotsTxt(DEFAULT_PRODUCTION_ORIGIN)
  const rules = robotsRules(generated)

  assert.ok(generated.includes(`Sitemap: ${DEFAULT_PRODUCTION_ORIGIN}/sitemap.xml`))
  assert.ok(generated.endsWith('\n'))
  for (const prefix of EXTRA_ROBOTS_DISALLOWS) {
    assert.ok(generated.includes(`Disallow: ${prefix}`), `missing Disallow: ${prefix}`)
  }
  assert.equal(isDisallowed('/', rules), false)
  for (const entry of ROUTE_SEO_TABLE) {
    if (entry.visibility === 'public-indexable') continue
    const samplePath = entry.pattern.replace(/:[^/]+/g, 'sample')
    assert.ok(isDisallowed(samplePath, rules), `${entry.pattern} must be disallowed`)
  }
})

test('robotsDisallowPrefix truncates at the first param segment', () => {
  assert.equal(robotsDisallowPrefix('/thread/:id'), '/thread/')
  assert.equal(robotsDisallowPrefix('/creators/:creatorKey'), '/creators/')
  assert.equal(robotsDisallowPrefix('/queue'), '/queue')
})

test('robots.txt override changes only the sitemap origin', () => {
  const canonical = generateRobotsTxt(DEFAULT_PRODUCTION_ORIGIN)
  const overridden = generateRobotsTxt('https://stage.example.com')

  assert.ok(overridden.includes('Sitemap: https://stage.example.com/sitemap.xml'))
  assert.equal(
    overridden.replace(
      /^Sitemap: \S+$/m,
      `Sitemap: ${DEFAULT_PRODUCTION_ORIGIN}/sitemap.xml`,
    ),
    canonical,
  )
})

test('escapeXml escapes every XML special character', () => {
  assert.equal(escapeXml('&<>"\''), '&amp;&lt;&gt;&quot;&apos;')
  assert.equal(escapeXml('https://comic-pile.vercel.app/'), 'https://comic-pile.vercel.app/')
})

test('writeArtifacts derives both build artifacts from the canonical sources', () => {
  const outDir = mkdtempSync(path.join(tmpdir(), 'comic-pile-sitemap-'))

  try {
    const result = writeArtifacts(outDir, DEFAULT_PRODUCTION_ORIGIN)
    const sitemap = readFileSync(path.join(outDir, 'sitemap.xml'), 'utf-8')
    const robots = readFileSync(path.join(outDir, 'robots.txt'), 'utf-8')

    assert.equal(result.urlCount, indexableRoutes().length)
    assert.deepEqual(
      locationsIn(sitemap),
      indexableRoutes().map((entry) => `${DEFAULT_PRODUCTION_ORIGIN}${entry.canonicalPath}`),
    )
    assert.equal(robots, generateRobotsTxt(DEFAULT_PRODUCTION_ORIGIN))
  } finally {
    rmSync(outDir, { recursive: true, force: true })
  }
})

test('default output directory matches the vite build outDir', () => {
  assert.equal(path.join(path.basename(path.dirname(DEFAULT_OUT_DIR)), path.basename(DEFAULT_OUT_DIR)), path.join('static', 'react'))
})
