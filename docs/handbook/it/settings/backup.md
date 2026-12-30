# Salvare e trasferire

Ci sono due modi per portare con te i tuoi dati:

| Vuoi … | Allora usa |
|---|---|
| proteggerti dalla perdita dei dati o trasferire tutto su un nuovo computer | un [backup](#create) |
| trasferire un solo nominativo, ma con la sua posta | l'[esportazione del nominativo](#move) |

::: warning La posta non è nel backup
Se vuoi conservare anche i messaggi, esporta in più il nominativo.
:::

## Creare un backup {#create}

1. Apri **[[nav_settings]] › [[set_program]] › [[set_backup]]**.
2. Conviene lasciare attive tutte le parti.
3. Scegli una password e ripetila.
4. Fai clic su **[[bk_create_btn]]** e scegli dove salvarlo, meglio se non solo sullo stesso computer.

![Creazione di un backup](/shots/it/backup.png)

**Ricorda bene la password.** Senza, il backup non si può aprire, nemmeno con l'aiuto di chi ha sviluppato il programma.

Puoi disattivare **[[bk_protect]]**. In quel caso nel backup mancano le password salvate. La tua chiave della stazione però vi è contenuta senza protezione: chi ha il file può spacciarsi per la tua stazione in modo hamterm.

## Ripristinare un backup {#restore}

1. Chiudi tutte le connessioni.
2. Fai clic su **[[bk_pick]]** e scegli il file che termina in `.htbak`.
3. Inserisci la password e fai clic su **[[bk_inspect]]**.
4. Scegli quali parti riprendere e fai clic su **[[bk_restore_btn]]**.

**Le parti scelte vengono sostituite, non integrate.** Se per esempio ripristini vecchi contatti, quelli aggiunti nel frattempo vanno persi.

Controlla poi le porte. Su un altro computer le porte seriali e le schede audio hanno spesso nomi diversi.

### Hai cambiato idea? {#undo}

Prima di ogni ripristino hamterm salva lo stato attuale. I cinque più recenti si trovano in fondo, in **[[bk_safety]]**, e da lì li puoi ripristinare.

## Trasferire un nominativo {#move}

Così trasferisci un singolo nominativo con chiave della stazione, accessi, contatti, registro e posta.

**Sul vecchio computer:**

1. Apri **[[nav_settings]] › [[set_station]] › [[set_nav_callsign]]** e fai clic su **[[po_edit]]** accanto al nominativo.
2. Fai clic su **[[cm_export]]**.
3. Scegli una password di almeno 8 caratteri e salva il file.

**Sul nuovo computer:**

1. Chiudi tutte le connessioni. Poi, nella stessa pagina, fai clic su **[[cm_import]]** e scegli il file. Al primo avvio funziona anche senza aver inserito un nominativo.
2. Inserisci la password e fai clic su **[[cm_import_check]]**. hamterm mostra che cosa contiene il file.
3. Fai clic su **[[cm_do_import]]**.
4. Assegna le porte al nominativo con **[[cm_assign_ports]]**. Le porte stesse non sono nel file.

::: danger Il nominativo esiste già lì?
Allora al posto di [[cm_do_import]] compare il pulsante **[[cm_replace]]**. Elimina messaggi, voci del registro e accessi che questo nominativo ha sul nuovo computer. I messaggi non sono compresi nemmeno nel salvataggio automatico.
:::
