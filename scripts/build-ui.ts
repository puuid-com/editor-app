// Builds the editor site from its own repo and saves its pages as static files
// in ui/, which Tauri puts inside the app. The site renders its pages in a
// Cloudflare Worker, so this asks a local preview of it for each one.
//
// The editor is expected next to this repo's folder, at ../../repos/editor.
// Set EDITOR_DIR to use another clone.
import { spawn } from 'node:child_process'
import { cpSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'

const root = join(import.meta.dir, '..')
const editor = resolve(root, process.env.EDITOR_DIR ?? '../../repos/editor')
const out = join(root, 'ui')
const port = 4187
const origin = `http://localhost:${port}`

const pages = [
  '/',
  '/about',
  '/changelog',
  '/fr/',
  '/fr/about',
  '/fr/changelog',
]
/** Files only the website needs. */
const skipped = new Set(['_headers', '.assetsignore', 'sw.js', 'og.png'])

async function run(...command: Array<string>) {
  const code = await Bun.spawn(command, {
    cwd: editor,
    stdout: 'inherit',
    stderr: 'inherit',
  }).exited
  if (code) throw new Error(`${command.join(' ')} failed in ${editor}`)
}

async function get(path: string) {
  const response = await fetch(origin + path, { redirect: 'error' })
  if (!response.ok) throw new Error(`${path} answered ${response.status}`)
  return response.text()
}

async function untilReady(failed: () => boolean) {
  for (let attempt = 0; attempt < 120; attempt++) {
    if (failed())
      throw new Error(`The preview stopped. Is port ${port} in use?`)
    try {
      return await get('/site.webmanifest')
    } catch {
      await Bun.sleep(250)
    }
  }
  throw new Error('The preview of the editor did not start.')
}

await run('bun', 'run', 'build')

rmSync(out, { recursive: true, force: true })
cpSync(join(editor, 'dist/client'), out, {
  recursive: true,
  filter: (path) => !skipped.has(basename(path)),
})

// Its own process group, so stopping it also stops what it started.
const preview = spawn(
  'bun',
  ['run', 'preview', '--port', String(port), '--strictPort'],
  { cwd: editor, stdio: 'ignore', detached: true },
)
try {
  const manifest = await untilReady(() => preview.exitCode !== null)
  writeFileSync(join(out, 'site.webmanifest'), manifest)
  for (const page of pages) {
    const file = join(out, page, 'index.html')
    mkdirSync(dirname(file), { recursive: true })
    // The site's nonce belongs to one response. Tauri adds its own.
    const html = (await get(page)).replaceAll(/(<[^>]*?) nonce="[^"]*"/g, '$1')
    writeFileSync(file, html)
  }
} finally {
  if (preview.pid && preview.exitCode === null) process.kill(-preview.pid)
}
console.log(`Saved ${pages.length} pages in ui/`)
