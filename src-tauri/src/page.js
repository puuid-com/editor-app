// Runs before the editor's own code. The pages load from tauri://localhost on
// macOS and http://tauri.localhost on Windows, and the editor expects to be at
// its web address, in a Chromium browser.
;(() => {
  const site = 'https://editor.puuid.com'

  // The router only takes http(s) pages for its own, and leaves the first one
  // unloaded otherwise. This is where it reads the address from.
  Object.defineProperty(window, 'origin', { value: site, configurable: true })

  // A share link has to open on the website, for someone without the app.
  const { clipboard } = navigator
  const writeText = clipboard.writeText.bind(clipboard)
  clipboard.writeText = (text) =>
    writeText(
      text.startsWith(`${location.origin}/`)
        ? site + text.slice(location.origin.length)
        : text,
    )

  // Only macOS uses WebKit. Windows prints like the website in Edge.
  if (location.protocol !== 'tauri:') return

  // WebKit prints a page for the whole height of the frame notes are printed
  // from, so one as tall as the paper adds a blank page. Its height has no
  // effect on the note.
  const style = new CSSStyleSheet()
  style.replaceSync(
    `iframe[aria-hidden='true'][style*='269mm'] { height: 100mm !important }`,
  )
  document.adoptedStyleSheets.push(style)
})()
