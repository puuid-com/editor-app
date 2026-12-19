// Installs the Windows app on the build machine, opens it and accepts the
// default workspace, saves a file there and types in a new one, then closes the
// window right away and checks that both are back the next time.
// Saves a screenshot.
//
//   bun scripts/smoke-windows.ts <setup.exe> <screenshot.png>
import { readFileSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { $ } from 'bun'

const [setup, screenshot] = process.argv.slice(2)
if (!setup || !screenshot) throw new Error('Usage: <setup.exe> <screenshot.png>')

const installed = await Bun.spawn([setup, '/S']).exited
if (installed) throw new Error(`The installer ended with ${installed}`)

// Build machines run as administrator, where WebView2 only takes browser
// arguments from this policy and not from its environment variable.
const policy =
  'HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments'
await $`reg add ${policy} /v editor-app.exe /t REG_SZ /d --remote-debugging-port=9222 /f`
async function until<T>(what: string, get: () => Promise<T>) {
  for (let attempt = 0; attempt < 120; attempt++) {
    const value = await get().catch(() => undefined)
    if (value) return value
    await Bun.sleep(500)
  }
  throw new Error(`Waited a minute for ${what}`)
}

/** Opens the app and waits for the editor, which only appears once it runs. */
async function open() {
  const app = Bun.spawn([
    join(process.env.LOCALAPPDATA ?? '', 'Editor', 'editor-app.exe'),
  ])
  const address = await until('the window', async () => {
    const response = await fetch('http://127.0.0.1:9222/json')
    const targets = (await response.json()) as Array<{
      url: string
      webSocketDebuggerUrl: string
    }>
    return targets.find(({ url }) => url.startsWith('http://tauri.localhost'))
      ?.webSocketDebuggerUrl
  })
  const socket = new WebSocket(address)
  await new Promise((resolve, reject) => {
    socket.onopen = resolve
    socket.onerror = reject
  })

  let calls = 0
  function call<T>(method: string, params: object = {}) {
    const id = ++calls
    return new Promise<T>((resolve) => {
      const listen = ({ data }: MessageEvent) => {
        const message = JSON.parse(String(data)) as { id?: number; result: T }
        if (message.id !== id) return
        socket.removeEventListener('message', listen)
        resolve(message.result)
      }
      socket.addEventListener('message', listen)
      socket.send(JSON.stringify({ id, method, params }))
    })
  }
  async function evaluate(expression: string) {
    const { result, exceptionDetails } = await call<{
      result: { value?: unknown; description?: string }
      exceptionDetails?: object
    }>('Runtime.evaluate', {
      expression,
      returnByValue: true,
      awaitPromise: true,
    })
    if (exceptionDetails) throw new Error(result.description)
    return result.value
  }
  async function close() {
    socket.close()
    // Without /F this asks the window to close, like its X button.
    await $`taskkill /PID ${app.pid}`
    const code = await Promise.race([app.exited, Bun.sleep(15_000)])
    if (code !== 0) throw new Error(`The app did not close: ${code}`)
  }

  await until('the editor', () =>
    evaluate(`document.querySelector('.cm-content') !== null`),
  )
  return { call, evaluate, close }
}

const text = 'Typed just before closing'
const workspaceButton = `[...document.querySelectorAll('[role=alertdialog] button')].at(-1)`
const first = await open()
await until('the workspace dialog', () =>
  first.evaluate(`${workspaceButton}?.disabled === false`),
)
await first.evaluate(`${workspaceButton}.click()`)
await until('the workspace', () =>
  first.evaluate(`!document.querySelector('[role=alertdialog]')`),
)
await first.evaluate(`(async () => {
  const folder = await editorDesktop.createDefaultWorkspace()
  const file = await folder.getFileHandle('saved.txt', { create: true })
  for (const text of ['first', 'saved é']) {
    const stream = await file.createWritable()
    await stream.write(text)
    await stream.close()
  }
  if ((await (await file.getFile()).text()) !== 'saved é')
    throw new Error('The file reads back differently')
})()`)
const saved = readFileSync(join(homedir(), 'Editor', 'saved.txt'), 'utf8')
if (saved !== 'saved é') throw new Error(`The file on disk holds ${saved}`)
await Bun.sleep(2000)
await first.evaluate(`document.querySelector('.cm-content').focus()`)
await first.call('Input.insertText', { text })
await first.close()

const second = await open()
await until('the text typed before closing', () =>
  second.evaluate(
    `document.querySelector('.cm-content').textContent.includes('${text}')`,
  ),
)
await until('the file in the workspace', () =>
  second.evaluate(
    `document.querySelector('aside').textContent.includes('saved.txt')`,
  ),
)
if (await second.evaluate(`!!document.querySelector('[role=alertdialog]')`))
  throw new Error('The app asked for a workspace again')
const { data } = await second.call<{ data: string }>('Page.captureScreenshot')
writeFileSync(screenshot, Buffer.from(data, 'base64'))
await second.close()
console.log('The app opens, keeps files and what was typed, and closes')
