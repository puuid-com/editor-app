// Publishes the installers in dist/ as a GitHub release, then tells installed
// apps about it. They all read latest.json from the release tagged `updates`,
// whose address never changes. Safe to run again if it stops halfway.
//
//   bun scripts/publish.ts <commit>
import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { $ } from 'bun'
import { version } from '../package.json'
import { notesFor } from './release-notes'

const [commit] = process.argv.slice(2)
if (!commit) throw new Error('Which commit is being released?')

const dist = join(import.meta.dir, '../dist')
const repo = 'puuid-com/editor-app'
const tag = `v${version}`
const notes = notesFor(version)
const files = readdirSync(dist)

/** An installer of this version, which the updater checks against `.sig`. */
function update(ending: string) {
  const name = files.find((file) => file.endsWith(ending))
  if (!name) throw new Error(`dist/ has no file ending in ${ending}`)
  return {
    url: `https://github.com/${repo}/releases/download/${tag}/${name}`,
    signature: readFileSync(join(dist, `${name}.sig`), 'utf8'),
  }
}

const mac = update('.app.tar.gz')
const latest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms: {
    'darwin-aarch64': mac,
    'darwin-x86_64': mac,
    'windows-x86_64': update('-setup.exe'),
  },
}

const exists = async (name: string) =>
  (await $`gh release view ${name} -R ${repo}`.quiet().nothrow()).exitCode === 0

if (!(await exists(tag))) {
  const downloads = files
    .filter((file) => !file.endsWith('.sig'))
    .map((file) => join(dist, file))
  // A prerelease until the downloads are signed. See the README.
  await $`gh release create ${tag} ${downloads} -R ${repo} --target ${commit} --title ${`Editor ${version}`} --notes ${notes} --prerelease`
}

const manifest = join(dist, 'latest.json')
writeFileSync(manifest, JSON.stringify(latest, null, 2))
if (!(await exists('updates'))) {
  await $`gh release create updates -R ${repo} --target ${commit} --title ${'Update feed'} --notes ${'Installed apps read this to find new versions. Download Editor from the other releases.'} --prerelease`
}
await $`gh release upload updates ${manifest} -R ${repo} --clobber`
console.log(`Published ${tag}`)
