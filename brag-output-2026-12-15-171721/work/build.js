const fs = require('fs');
const path = require('path');

const work = __dirname;
const tpl = fs.readFileSync(path.join(work, 'composition.template.html'), 'utf8');

const FONT_DIR = '/usr/share/fonts/TTF';
const REG = path.join(FONT_DIR, 'JetBrainsMonoNerdFontMono-Regular.ttf');
const BOLD = path.join(FONT_DIR, 'JetBrainsMonoNerdFontMono-Bold.ttf');

const out = tpl
  .replace('__FONT_REG__', fs.readFileSync(REG).toString('base64'))
  .replace('__FONT_BOLD__', fs.readFileSync(BOLD).toString('base64'));

const dest = path.join(work, 'composition.html');
fs.writeFileSync(dest, out);
console.log('wrote', dest, (out.length / 1024).toFixed(0) + 'KB');
