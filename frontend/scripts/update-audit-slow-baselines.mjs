#!/usr/bin/env node
/**
 * Update stored audit slow baselines from recent Playwright JSON report(s).
 *
 * Usage:
 *   node frontend/scripts/update-audit-slow-baselines.mjs <report.json> [more.json ...]
 *
 * The stored number comes from recent runs and can go down as well as up: for
 * each labeled measurement seen in the reports, the baseline becomes the
 * maximum observed duration across the supplied reports (rounded up). Re-run on
 * newer reports to refresh the numbers.
 */
import fs from 'node:fs'
import path from 'node:path'

const baselinePath = path.resolve('frontend/src/test/audit-slow-baselines.json')
const objectToString = Object.prototype.toString

function isObjectLike(value) {
  if (value === null || value === undefined) return false
  const tag = objectToString.call(value)
  return tag === '[object Object]' || tag === '[object Array]'
}

function collectAnnotations(node, out) {
  if (!isObjectLike(node)) return
  if (Array.isArray(node)) {
    for (const item of node) collectAnnotations(item, out)
    return
  }
  if (Array.isArray(node.annotations)) {
    for (const annotation of node.annotations) out.push(annotation)
  }
  for (const value of Object.values(node)) {
    if (isObjectLike(value)) collectAnnotations(value, out)
  }
}

function parseObservedMs(description) {
  // "label took 1400 ms (slow threshold: 1000 ms)" -> observed=1400
  const match = /^(.+) took (\d+) ms \(slow threshold: (\d+) ms\)$/.exec(description ?? '')
  if (!match) return null
  return { label: match[1], observedMs: Number(match[2]), thresholdMs: Number(match[3]) }
}

const reports = process.argv.slice(2)
if (reports.length === 0) {
  console.error('Usage: node frontend/scripts/update-audit-slow-baselines.mjs <playwright-json-report> [...]')
  process.exit(2)
}

const observed = new Map()
for (const reportPath of reports) {
  const report = JSON.parse(fs.readFileSync(reportPath, 'utf8'))
  const annotations = []
  collectAnnotations(report, annotations)
  for (const annotation of annotations) {
    if (annotation?.type !== 'slow' && annotation?.type !== 'audit-timing') continue
    const parsed = parseObservedMs(annotation.description)
    if (!parsed) continue
    const prev = observed.get(parsed.label) ?? 0
    if (parsed.observedMs > prev) observed.set(parsed.label, parsed.observedMs)
  }
}

if (observed.size === 0) {
  console.error('No audit timing annotations found in the supplied report(s); baselines unchanged.')
  process.exit(1)
}

const current = JSON.parse(fs.readFileSync(baselinePath, 'utf8'))
const baselines = { ...(current.baselines ?? {}) }
for (const [label, ms] of observed) {
  baselines[label] = Math.ceil(ms)
}

const next = {
  ...current,
  baselines: Object.fromEntries(Object.keys(baselines).sort().map((key) => [key, baselines[key]])),
}
fs.writeFileSync(baselinePath, JSON.stringify(next, null, 2) + '\n')

for (const [label, ms] of [...observed.entries()].sort(([a], [b]) => a.localeCompare(b))) {
  console.log(`${label}: ${ms} ms`)
}
