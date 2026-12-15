import { createHash } from 'crypto';
import fs from 'fs';

const content = fs.readFileSync('frontend/public/appearance-boot.js', 'utf8');
const hash = createHash('sha256').update(content).digest('base64');
console.log('sha256-' + hash);
