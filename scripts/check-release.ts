// Stops a push to main that can't become a release, before anything is built.
import { $ } from 'bun'
import { version } from '../package.json'
import { notesFor } from './release-notes'

notesFor(version)
const tag = await $`git ls-remote --tags origin ${`refs/tags/v${version}`}`.text()
if (tag)
  throw new Error(`v${version} is already released. Bump it in package.json.`)
console.log(`v${version} can be released`)
