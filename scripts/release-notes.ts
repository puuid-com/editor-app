import { readFileSync } from 'node:fs'
import { join } from 'node:path'

/** What CHANGELOG.md says about a version, without its heading. */
export function notesFor(version: string) {
  const changelog = readFileSync(
    join(import.meta.dir, '../CHANGELOG.md'),
    'utf8',
  )
  const entry = changelog
    .split(/^## /m)
    .find((section) => section.startsWith(`[${version}]`))
  const notes = entry?.slice(entry.indexOf('\n')).trim()
  if (!notes) throw new Error(`CHANGELOG.md has no entry for ${version}`)
  return notes
}
