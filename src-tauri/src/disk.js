// The File System Access API the editor opens and saves files with, on top of
// `disk.rs`. WebKit has none, and the one in WebView2 asks for access again
// each time the app opens and can't start from a folder the app suggests.
;(() => {
  const invoke = async (command, args, options) => {
    try {
      return await window.__TAURI_INTERNALS__.invoke(command, args, options)
    } catch (error) {
      if (error?.name === 'TypeError') throw new TypeError(error.message)
      throw error?.name ? new DOMException(error.message, error.name) : error
    }
  }

  // The types a file gets from its name, for images shown straight from disk.
  const types = {
    apng: 'image/apng',
    avif: 'image/avif',
    bmp: 'image/bmp',
    gif: 'image/gif',
    ico: 'image/x-icon',
    jfif: 'image/jpeg',
    jpeg: 'image/jpeg',
    jpg: 'image/jpeg',
    png: 'image/png',
    svg: 'image/svg+xml',
    webp: 'image/webp',
  }

  // Handles are stored in IndexedDB, which keeps these three fields and drops
  // the class. `reviveHandle` gives it back.
  class Handle {
    constructor({ kind, name, path }) {
      this.kind = kind
      this.name = name
      this.path = path
    }
    async queryPermission() {
      const granted = await invoke('disk_granted', { path: this.path })
      return granted ? 'granted' : 'denied'
    }
    requestPermission() {
      return this.queryPermission()
    }
    async isSameEntry(other) {
      if (!(other instanceof Handle) || other.kind !== this.kind) return false
      if (other.path === this.path) return true
      return invoke('disk_same', { a: this.path, b: other.path })
    }
    async move(name) {
      this.path = await invoke('disk_rename', { path: this.path, name })
      this.name = name
    }
  }

  // One write at a time, so that the last one asked for is the one that stays.
  let writing = Promise.resolve()
  const write = (path, data) => {
    const written = writing.then(() =>
      invoke('disk_write', data, {
        headers: { path: encodeURIComponent(path) },
      }),
    )
    writing = written.catch(() => {})
    return written
  }

  class FileHandle extends Handle {
    async getFile() {
      const data = await invoke('disk_read', { path: this.path })
      const extension = this.name.split('.').at(-1).toLowerCase()
      return new File([data.slice(8)], this.name, {
        lastModified: new DataView(data).getFloat64(0, true),
        type: types[extension] ?? '',
      })
    }
    /** Takes whole contents in order, all the editor writes. */
    async createWritable() {
      const { path } = this
      const chunks = []
      return {
        write: async (chunk) => void chunks.push(chunk),
        abort: async () => void (chunks.length = 0),
        close: async () =>
          write(path, new Uint8Array(await new Blob(chunks).arrayBuffer())),
      }
    }
  }

  class DirectoryHandle extends Handle {
    async #child(name, kind, { create = false } = {}) {
      const path = await invoke('disk_child', {
        parent: this.path,
        name,
        folder: kind === 'directory',
        create,
      })
      return handle({ kind, name, path })
    }
    getFileHandle(name, options) {
      return this.#child(name, 'file', options)
    }
    getDirectoryHandle(name, options) {
      return this.#child(name, 'directory', options)
    }
    async removeEntry(name, { recursive = false } = {}) {
      const path = `${this.path}/${name}`
      await invoke('disk_remove', { path, recursive })
    }
    /** The names that lead from this folder to `other`, or null outside it. */
    async resolve(other) {
      if (!(other instanceof Handle)) return null
      return invoke('disk_resolve', { folder: this.path, path: other.path })
    }
    async *values() {
      const entries = await invoke('disk_list', { path: this.path })
      yield* entries.map(handle)
    }
    async *keys() {
      for await (const entry of this.values()) yield entry.name
    }
    async *entries() {
      for await (const entry of this.values()) yield [entry.name, entry]
    }
    [Symbol.asyncIterator]() {
      return this.entries()
    }
  }

  const handle = (entry) =>
    entry.kind === 'file' ? new FileHandle(entry) : new DirectoryHandle(entry)

  // WebView2's own handles, from a drop or an earlier version of the app, throw
  // when compared with these. They are never the same file or folder.
  const compareWith = (prototype, method, other) => {
    const compare = prototype?.[method]
    if (!compare) return
    prototype[method] = async function (entry) {
      return entry instanceof Handle ? other : compare.call(this, entry)
    }
  }
  compareWith(window.FileSystemHandle?.prototype, 'isSameEntry', false)
  compareWith(window.FileSystemDirectoryHandle?.prototype, 'resolve', null)

  const start = (options) => options?.startIn?.path ?? null
  const chosen = (entry) => {
    if (!entry) throw new DOMException('Nothing was picked', 'AbortError')
    return handle(entry)
  }

  const define = (name, value) =>
    Object.defineProperty(window, name, { value, configurable: true })

  define('showOpenFilePicker', async (options) => {
    const entries = await invoke('disk_pick_files', {
      start: start(options),
      multiple: options?.multiple ?? false,
    })
    return entries.length ? entries.map(handle) : [chosen()]
  })
  define('showSaveFilePicker', async (options) =>
    chosen(
      await invoke('disk_pick_save', {
        start: start(options),
        name: options?.suggestedName ?? '',
      }),
    ),
  )
  define('showDirectoryPicker', async (options) =>
    chosen(await invoke('disk_pick_folder', { start: start(options) })),
  )

  // Tells the editor it is in this app. `src/lib/desktop.ts` there says what
  // each part is for.
  define('editorDesktop', {
    defaultWorkspace: () => invoke('disk_default_workspace'),
    createDefaultWorkspace: async () =>
      handle(await invoke('disk_create_default_workspace')),
    reviveHandle: (stored) =>
      stored.path && !(stored instanceof Handle) ? handle(stored) : stored,
    beforeQuit: null,
  })
})()
