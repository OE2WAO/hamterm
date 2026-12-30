import { defineConfig } from "vitepress";
import { labelsPlugin, langOf, resolveLabels } from "./labels.mjs";

type Lang = "de" | "en" | "it";
/** Text der Sprache aus den drei Fassungen. */
const pick = (lang: Lang) => <T,>(de: T, en: T, it: T): T => ({ de, en, it })[lang];
const label = (lang: Lang, key: string) => resolveLabels(`[[${key}]]`, lang, "config.mts");

/** Seitenleiste: je Sprache dieselben Seiten, Bezeichnungen des Programms, wo es welche gibt. */
function sidebar(lang: Lang) {
  const t = pick(lang);
  const page = (text: string, link: string) => ({ text, link: `/${lang}/${link}` });
  const terminal = [
    {
      text: label(lang, "nav_terminal"),
      items: [
        page(t("Überblick", "Overview", "Panoramica"), "terminal/"),
        page(t("Verbindungen", "Connections", "Connessioni"), "terminal/connections"),
        page(label(lang, "set_incoming"), "terminal/incoming"),
        page(t("Texte und Fernsteuerbefehle", "Texts and remote commands", "Testi e comandi remoti"), "terminal/texts"),
        page(t("Dateien übertragen", "Transferring files", "Trasferire file"), "terminal/files"),
        page(label(lang, "adv_hamterm"), "terminal/hamterm-mode"),
      ],
    },
  ];
  const monitor = [
    {
      text: label(lang, "nav_monitor"),
      items: [page(t("Überblick", "Overview", "Panoramica"), "monitor/"), page("TRACE", "monitor/trace"), page(t("Bake senden", "Sending a beacon", "Inviare un beacon"), "monitor/beacon")],
    },
  ];
  const mailAndAprs = [
    {
      text: label(lang, "nav_mail"),
      items: [
        page(t("Überblick", "Overview", "Panoramica"), "mail/"),
        page(t("Einrichten", "Setup", "Configurazione"), "mail/setup"),
        page(t("Schreiben und Anhänge", "Writing and attachments", "Scrivere e allegati"), "mail/compose"),
        page(t("Rubriken", "Boards", "Rubriche"), "mail/boards"),
        page(t("Mail über Funk", "Mail over radio", "Posta via radio"), "mail/radio"),
      ],
    },
    {
      text: label(lang, "nav_aprs"),
      items: [
        page(t("Überblick", "Overview", "Panoramica"), "aprs/"),
        page(t("Einrichten", "Setup", "Configurazione"), "aprs/setup"),
        page(t("Karte bedienen", "Using the map", "Usare la mappa"), "aprs/map"),
        page(t("Nachrichten", "Messages", "Messaggi"), "aprs/messages"),
        page(t("Objekte setzen", "Placing objects", "Impostare oggetti"), "aprs/objects"),
        page(t("Kartenquellen", "Map sources", "Fonti delle mappe"), "aprs/sources"),
      ],
    },
  ];
  const contacts = [
    {
      text: t("Kontakte und Logbuch", "Contacts and log", "Contatti e registro"),
      items: [page(label(lang, "nav_stations"), "contacts/"), page(t("Automatisch anmelden", "Logging in automatically", "Accesso automatico"), "contacts/login"), page(label(lang, "nav_log"), "contacts/log")],
    },
  ];
  const options = [
    {
      text: label(lang, "nav_settings"),
      items: [
        page(t("Überblick", "Overview", "Panoramica"), "settings/"),
        page(t("Darstellung, Sprache, Hinweise", "Appearance, language, notifications", "Aspetto, lingua, notifiche"), "settings/appearance"),
        page(t("Sichern und umziehen", "Backing up and moving", "Salvare e trasferire"), "settings/backup"),
        page(label(lang, "set_diagnostics"), "settings/diagnostics"),
      ],
    },
  ];
  const help = [
    { text: t("Hilfe", "Help", "Aiuto"), items: [page(t("Häufige Fragen", "Frequently asked questions", "Domande frequenti"), "help/"), page(t("Fachbegriffe", "Glossary", "Glossario"), "help/glossary"), page(label(lang, "ab_legal"), "help/license"), page(t("Code-Signatur und Datenschutz", "Code signing and privacy", "Firma del codice e privacy"), "help/code-signing")] },
  ];
  return [
    {
      text: t("Erste Schritte", "Getting started", "Primi passi"),
      items: [
        page(t("Installation", "Installation", "Installazione"), "start/installation"),
        page(t("Rufzeichen einrichten", "Set up your callsign", "Configurare il nominativo"), "start/callsign"),
        page(t("Erste Verbindung", "First connection", "Prima connessione"), "start/first-connection"),
        page(t("Für den Notfall", "For emergencies", "Per le emergenze"), "start/emergency"),
      ],
    },
    {
      text: label(lang, "set_ports"),
      items: [
        page(t("Übersicht und Auswahl", "Overview and choice", "Panoramica e scelta"), "ports/"),
        page("AXUDP (HAMNET)", "ports/axudp"),
        page(t("KISS über TCP (Direwolf)", "KISS over TCP (Direwolf)", "KISS su TCP (Direwolf)"), "ports/kiss-tcp"),
        page(t("KISS seriell (USB, Bluetooth)", "Serial KISS (USB, Bluetooth)", "KISS seriale (USB, Bluetooth)"), "ports/kiss-serial"),
        page("Kenwood", "ports/kenwood"),
        page(t("Soundkarte", "Sound card", "Scheda audio"), "ports/soundcard"),
        page("PTT", "ports/ptt"),
        page(t("Verfahren und weitere Modems", "Modes and additional modems", "Modi e modem aggiuntivi"), "ports/modems"),
        page(t("Externes Modem (ARDOP, VARA)", "External modem (ARDOP, VARA)", "Modem esterno (ARDOP, VARA)"), "ports/external-modem"),
        page(t("Parameter", "Parameters", "Parametri"), "ports/parameters"),
        page(t("Fehlersuche", "Troubleshooting", "Ricerca guasti"), "ports/troubleshooting"),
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
  const t = pick(lang);
  return {
    nav: [{ text: "Download", link: `${REPO}/releases` }],
    sidebar: sidebar(lang),
    outline: { label: t("Auf dieser Seite", "On this page", "In questa pagina"), level: [2, 3] as [number, number] },
    docFooter: { prev: t("Zurück", "Previous", "Indietro"), next: t("Weiter", "Next", "Avanti") },
    darkModeSwitchLabel: t("Darstellung", "Appearance", "Aspetto"),
    lightModeSwitchTitle: t("Helle Darstellung", "Switch to light theme", "Passa al tema chiaro"),
    darkModeSwitchTitle: t("Dunkle Darstellung", "Switch to dark theme", "Passa al tema scuro"),
    sidebarMenuLabel: t("Inhalt", "Contents", "Indice"),
    returnToTopLabel: t("Nach oben", "Return to top", "Torna su"),
    langMenuLabel: t("Sprache wechseln", "Change language", "Cambia lingua"),
    notFound: t(
      { title: "Seite nicht gefunden", quote: "Diese Seite gibt es im Handbuch nicht.", linkText: "Zur Startseite" },
      { title: "Page not found", quote: "This page does not exist in the handbook.", linkText: "To the start page" },
      { title: "Pagina non trovata", quote: "Questa pagina non esiste nel manuale.", linkText: "Alla pagina iniziale" },
    ),
    footer: { message: `GPL-3.0 · OE2WAO Mike · <a href="/hamterm/${lang}/help/code-signing.html">${t("Code-Signatur und Datenschutz", "Code signing and privacy", "Firma del codice e privacy")}</a>` },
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
    const lang = langOf(pageData.relativePath) as Lang;
    const alt = pick(lang)(
      "hamterm-Logo mit dem Text: Kommunikationsterminal für den Amateurfunk",
      "hamterm logo with the text: Communication terminal for amateur radio",
      "Logo di hamterm con il testo: Terminale di comunicazione per i radioamatori",
    );
    return [
      ["meta", { property: "og:type", content: "website" }],
      ["meta", { property: "og:title", content: pageData.title ? `${pageData.title} | hamterm` : "hamterm" }],
      ["meta", { property: "og:image", content: `${SITE}og-${lang}.png` }],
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
    it: {
      label: "Italiano",
      lang: "it",
      description: "Manuale di hamterm, il terminale di comunicazione per i radioamatori",
      themeConfig: theme("it"),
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
          it: {
            translations: {
              button: { buttonText: "Cerca", buttonAriaLabel: "Cerca nel manuale" },
              modal: {
                displayDetails: "Risultati dettagliati",
                resetButtonTitle: "Svuota la ricerca",
                backButtonTitle: "Chiudi la ricerca",
                noResultsText: "Nessun risultato per",
                footer: {
                  selectText: "aprire",
                  navigateText: "spostarsi",
                  closeText: "chiudere",
                },
              },
            },
          },
        },
      },
    },
  },
});
