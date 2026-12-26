// Läuft vor der Oberfläche im Browser: ersetzt die Tauri-Brücke durch Beispieldaten.
// `data` kommt aus fixtures.mjs; ein unbekannter Befehl wird gemerkt und bricht die Aufnahme ab.
export function installBridge(data) {
  const callbacks = new Map();
  const listeners = new Map();
  let next = 1;
  window.__shots = {
    unknown: [],
    emit(event, payload) {
      for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback(cb) {
      const id = next++;
      callbacks.set(id, cb);
      return id;
    },
    unregisterCallback: (id) => callbacks.delete(id),
    convertFileSrc: (p) => p,
    async invoke(cmd, args) {
      if (cmd === "plugin:event|listen") {
        listeners.set(args.event, [...(listeners.get(args.event) ?? []), args.handler]);
        return args.handler;
      }
      // Antwort je Rufzeichen, falls vorhanden („befehl:RUFZEICHEN“).
      const own = `${cmd}:${args?.call}`;
      if (own in data) return structuredClone(data[own]);
      if (cmd in data) return structuredClone(data[cmd]);
      window.__shots.unknown.push(cmd);
      throw new Error(`Befehl ohne Beispieldaten: ${cmd}`);
    },
  };
}
