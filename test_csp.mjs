import { createHash } from 'crypto';
import fs from 'fs';

const reportedHash = 'SbZRXRcWSnGcWOEJkOHnm2bWrnvPoP+uehEq1TjAnig=';
const hash = content => createHash('sha256').update(content).digest('base64');
const candidates = [
  {
    source: 'frontend/public/appearance-boot.js',
    type: 'external same-origin script',
    content: fs.readFileSync('frontend/public/appearance-boot.js', 'utf8'),
  },
];

const html = fs.readFileSync('frontend/index.html', 'utf8');
for (const match of html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)) {
  const [, attributes, content] = match;
  if (/\bsrc\s*=/i.test(attributes)) continue;

  const type = attributes.match(/\btype\s*=\s*["']([^"']*)["']/i)?.[1] ?? 'text/javascript';
  candidates.push({
    source: 'frontend/index.html inline <script>',
    type,
    content,
  });
}

console.log(`Reported SHA-256: sha256-${reportedHash}`);
for (const candidate of candidates) {
  const candidateHash = hash(candidate.content);
  console.log(
    `${candidate.source} (${candidate.type}): sha256-${candidateHash}` +
      (candidateHash === reportedHash ? ' MATCH' : ' (no match)'),
  );
}
