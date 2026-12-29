import { defineConfig } from "vitepress";
import { labelsPlugin, resolveLabels } from "./labels.mjs";

type Lang = "de" | "en";
const label = (lang: Lang, key: string) => resolveLabels(`[[${key}]]`, lang, "config.mts");

/** Seitenleiste: je Sprache dieselben Seiten, Bezeichnungen des Programms, wo es welche gibt. */
function sidebar(lang: Lang) {
  const de = lang === "de";
  const page = (text: string, link: string) => ({ text, link: `/${lang}/${link}` });
  const terminal = [
    {
      text: label(lang, "nav_terminal"),
      items: [
        page(de ? "Überblick" : "Overview", "terminal/"),
        page(de ? "Verbindungen" : "Connections", "terminal/connections"),
        page(label(lang, "set_incoming"), "terminal/incoming"),
        page(de ? "Texte und Fernsteuerbefehle" : "Texts and remote commands", "terminal/texts"),
        page(de ? "Dateien übertragen" : "Transferring files", "terminal/files"),
        page(label(lang, "adv_hamterm"), "terminal/hamterm-mode"),
      ],
    },
  ];
  const monitor = [
    {
      text: label(lang, "nav_monitor"),
      items: [page(de ? "Überblick" : "Overview", "monitor/"), page("TRACE", "monitor/trace"), page(de ? "Bake senden" : "Sending a beacon", "monitor/beacon")],
    },
  ];
  const mailAndAprs = [
    {
      text: label(lang, "nav_mail"),
      items: [
        page(de ? "Überblick" : "Overview", "mail/"),
        page(de ? "Einrichten" : "Setup", "mail/setup"),
        page(de ? "Schreiben und Anhänge" : "Writing and attachments", "mail/compose"),
        page(de ? "Rubriken" : "Boards", "mail/boards"),
        page(de ? "Mail über Funk" : "Mail over radio", "mail/radio"),
      ],
    },
    {
      text: label(lang, "nav_aprs"),
      items: [
        page(de ? "Überblick" : "Overview", "aprs/"),
        page(de ? "Einrichten" : "Setup", "aprs/setup"),
        page(de ? "Karte bedienen" : "Using the map", "aprs/map"),
        page(de ? "Nachrichten" : "Messages", "aprs/messages"),
        page(de ? "Objekte setzen" : "Placing objects", "aprs/objects"),
        page(de ? "Kartenquellen" : "Map sources", "aprs/sources"),
      ],
    },
  ];
  const contacts = [
    {
      text: de ? "Kontakte und Logbuch" : "Contacts and log",
      items: [page(label(lang, "nav_stations"), "contacts/"), page(de ? "Automatisch anmelden" : "Logging in automatically", "contacts/login"), page(label(lang, "nav_log"), "contacts/log")],
    },
  ];
  const options = [
    {
      text: label(lang, "nav_settings"),
      items: [
        page(de ? "Überblick" : "Overview", "settings/"),
        page(de ? "Darstellung, Sprache, Hinweise" : "Appearance, language, notifications", "settings/appearance"),
        page(de ? "Sichern und umziehen" : "Backing up and moving", "settings/backup"),
        page(label(lang, "set_diagnostics"), "settings/diagnostics"),
      ],
    },
  ];
  const help = [
    { text: de ? "Hilfe" : "Help", items: [page(de ? "Häufige Fragen" : "Frequently asked questions", "help/"), page(de ? "Fachbegriffe" : "Glossary", "help/glossary"), page(label(lang, "ab_legal"), "help/license"), page(de ? "Code-Signatur und Datenschutz" : "Code signing and privacy", "help/code-signing")] },
  ];
  return [
    {
      text: de ? "Erste Schritte" : "Getting started",
      items: [
        page("Installation", "start/installation"),
        page(de ? "Rufzeichen einrichten" : "Set up your callsign", "start/callsign"),
        page(de ? "Erste Verbindung" : "First connection", "start/first-connection"),
        page(de ? "Für den Notfall" : "For emergencies", "start/emergency"),
      ],
    },
    {
      text: label(lang, "set_ports"),
      items: [
        page(de ? "Übersicht und Auswahl" : "Overview and choice", "ports/"),
        page("AXUDP (HAMNET)", "ports/axudp"),
        page(de ? "KISS über TCP (Direwolf)" : "KISS over TCP (Direwolf)", "ports/kiss-tcp"),
        page(de ? "KISS seriell (USB, Bluetooth)" : "Serial KISS (USB, Bluetooth)", "ports/kiss-serial"),
        page("Kenwood", "ports/kenwood"),
        page(de ? "Soundkarte" : "Sound card", "ports/soundcard"),
        page("PTT", "ports/ptt"),
        page(de ? "Verfahren und weitere Modems" : "Modes and additional modems", "ports/modems"),
        page(de ? "Externes Modem (ARDOP, VARA)" : "External modem (ARDOP, VARA)", "ports/external-modem"),
        page(de ? "Parameter" : "Parameters", "ports/parameters"),
        page(de ? "Fehlersuche" : "Troubleshooting", "ports/troubleshooting"),
      ],
    },
    ...terminal,
    ...monitor,
    ...mailAndAprs,
    ...contacts,
    ...options,
    ...help,
  ];
}

const REPO = "https://github.com/OE2WAO/hamterm";
/** Öffentliche Adresse des Handbuchs (für absolute Bildadressen). */
const SITE = "https://oe2wao.github.io/hamterm/";

function theme(lang: Lang) {
  const de = lang === "de";
  return {
    nav: [{ text: "Download", link: `${REPO}/releases` }],
    sidebar: sidebar(lang),
    outline: { label: de ? "Auf dieser Seite" : "On this page", level: [2, 3] as [number, number] },
    docFooter: { prev: de ? "Zurück" : "Previous", next: de ? "Weiter" : "Next" },
    darkModeSwitchLabel: de ? "Darstellung" : "Appearance",
    lightModeSwitchTitle: de ? "Helle Darstellung" : "Switch to light theme",
    darkModeSwitchTitle: de ? "Dunkle Darstellung" : "Switch to dark theme",
    sidebarMenuLabel: de ? "Inhalt" : "Contents",
    returnToTopLabel: de ? "Nach oben" : "Return to top",
    langMenuLabel: de ? "Sprache wechseln" : "Change language",
    notFound: de
      ? { title: "Seite nicht gefunden", quote: "Diese Seite gibt es im Handbuch nicht.", linkText: "Zur Startseite" }
      : { title: "Page not found", quote: "This page does not exist in the handbook.", linkText: "To the start page" },
    footer: { message: `GPL-3.0 · OE2WAO Mike · <a href="/hamterm/${lang}/help/code-signing.html">${de ? "Code-Signatur und Datenschutz" : "Code signing and privacy"}</a>` },
  };
}

export default defineConfig({
  title: "hamterm",
  base: "/hamterm/",
  srcExclude: ["tests/**", "shots/**", "README.md"],
  // Schriften aus der Oberfläche liegen außerhalb des Handbuchs.
  vite: { server: { fs: { allow: ["../.."] } } },
  head: [["link", { rel: "icon", type: "image/png", href: "/hamterm/icon.png" }]],
  // Vorschaubild für geteilte Links (Messenger, Foren), je Sprache.
  transformHead({ pageData }) {
    const de = pageData.relativePath.startsWith("de/");
    const alt = de
      ? "hamterm-Logo mit dem Text: Kommunikationsterminal für den Amateurfunk"
      : "hamterm logo with the text: Communication terminal for amateur radio";
    return [
      ["meta", { property: "og:type", content: "website" }],
      ["meta", { property: "og:title", content: pageData.title ? `${pageData.title} | hamterm` : "hamterm" }],
      ["meta", { property: "og:image", content: `${SITE}og-${de ? "de" : "en"}.png` }],
      ["meta", { property: "og:image:width", content: "1200" }],
      ["meta", { property: "og:image:height", content: "630" }],
      ["meta", { property: "og:image:alt", content: alt }],
      ["meta", { name: "twitter:card", content: "summary_large_image" }],
    ];
  },
  markdown: { config: labelsPlugin },
  locales: {
    de: {
      label: "Deutsch",
      lang: "de",
      description: "Handbuch zu hamterm, dem Kommunikationsterminal für den Amateurfunk",
      themeConfig: theme("de"),
    },
    en: {
      label: "English",
      lang: "en",
      description: "Handbook for hamterm, the communication terminal for amateur radio",
      themeConfig: theme("en"),
    },
  },
  themeConfig: {
    logo: "/icon.png",
    socialLinks: [{ icon: "github", link: REPO }],
    search: {
      provider: "local",
      options: {
        locales: {
          de: {
            translations: {
              button: { buttonText: "Suchen", buttonAriaLabel: "Handbuch durchsuchen" },
              modal: {
                displayDetails: "Ausführliche Treffer",
                resetButtonTitle: "Suche leeren",
                backButtonTitle: "Suche schließen",
                noResultsText: "Keine Treffer für",
                footer: {
                  selectText: "öffnen",
                  navigateText: "wechseln",
                  closeText: "schließen",
                },
              },
            },
          },
        },
      },
    },
  },
});
