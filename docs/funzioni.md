# Usare Alfred ogni giorno

Le immagini sono catture del renderer dell’app a 800 × 1280 pixel con account, appuntamenti e contenuti di esempio. Le scelte permanenti si trovano in **Impostazioni**. **Altro** raccoglie i controlli di funzionamento e la guida ai comandi.

## Home, agenda e promemoria

L’orologio lascia spazio all’appuntamento in corso o al successivo. Il lettore compatto permette di mettere in pausa e riprendere la riproduzione senza uscire dalla Home. Da **HA** si entra nella dashboard iniziale dell’account collegato. In assenza di dati meteo la relativa scheda rimane nascosta.

Apri **Impostazioni → Calendari**, seleziona i calendari che vuoi vedere e salva. Alfred interroga quelli accessibili all’utente Home Assistant, inclusi i condivisi. Salvare una selezione vuota disattiva la sincronizzazione. La scelta sopravvive al riavvio ed è distinta per server e utente. Un calendario senza appuntamenti è sano. I promemoria dettati sul dispositivo restano utilizzabili indipendentemente dal calendario. [Selezione, permessi e cambio account](../development/alfred-vertical-src/docs/personal-calendar.md) · [Agenda e aggiornamento della Home](../development/alfred-vertical-src/docs/home-calendar.md)

## Parlare con Alfred

| Frasi disponibili | Non disturbare |
|:---:|:---:|
| <img src="images/voce.png" width="230" alt="Guida touch alle frasi riconosciute"> | <img src="images/dnd.png" width="230" alt="Durata e regola Home Assistant per Non disturbare"> |

Pronuncia **Okay Alfred** oppure tocca **Parla**. Timer, sveglie, ora, volume e navigazione usano i comandi locali del personaggio. **Altro → Comandi vocali** mostra le frasi della grammatica attiva nella lingua selezionata. Le richieste libere passano alla pipeline Assist del proprio Home Assistant tramite Wyoming. Il servizio brain offre memoria, promemoria e strumenti per la casa all’agente configurato. La disponibilità di lista della spesa, meteo e attività AI dipende dalle risorse abilitate nell’installazione. I comandi per serrature, allarmi e porte sono bloccati, quelli per tapparelle e valvole richiedono conferma. [Guida ai comandi](../development/alfred-vertical-src/docs/voice-commands.md)

**Impostazioni → Frase di attivazione** permette di scegliere tra i modelli installati e salvare con riavvio. Il nome annunciato in rete segue il profilo scelto. Per aggiungere una frase servono modello microWakeWord v2 e manifesto compatibili. Il pacchetto Linux comprende il modello di attivazione di Tater Totterson e lo stop di ESPHome. [Modelli e requisiti](../development/alfred-vertical-src/docs/wake-word-settings.md)

**Modalità di ascolto.** Il percorso con trascrizione usa Assist. L’audio originale richiede l’integrazione facoltativa Alfred Direct Audio, una pipeline dedicata e le entità STT e conversazione scelte dall’amministratore. Questa modalità può inviare la frase a Google per l’elaborazione. Il selettore fisico del microfono prevale sui controlli software. [Installazione, flusso audio e versione HA verificata](../development/alfred-vertical-src/integrations/alfred_audio/README.md)

**Non disturbare.** Dal centro di controllo si invertono temporaneamente gli avvisi. In Impostazioni si scelgono 15 minuti, un’ora o nessuna scadenza. Un secondo tocco termina l’intervallo. Se si segue una regola Home Assistant, alla scadenza torna in vigore il suo stato corrente. Il comando manuale funziona anche senza una regola. [Configurazione facoltativa della regola](../development/alfred-vertical-src/FORK.md#do-not-disturb)

## Musica, radio e AirPlay

**Music Assistant** espone radio, playlist, album, artisti e brani del server collegato. Scegli un elemento dal catalogo per riprodurlo sul ricevitore Squeezelite del Lenovo. L’installer associa automaticamente il lettore solo quando l’identità di rete individua una sola entità Music Assistant. Senza corrispondenza, controlla il ricevitore e l’integrazione in Home Assistant. Il volume condiviso sincronizza i cambi locali e quelli del player. Il catalogo dipende dai provider effettivamente configurati.

**Radio RetroDeck.** Le 35 mascherine riprendono autoradio diverse. Si cambia stazione con la manopola, si cercano emittenti in Radio Browser e si ritrovano le preferite. Aspetto e illuminazione si scelgono nelle impostazioni della radio. Per l’ascolto serve il percorso di riproduzione Music Assistant. [Origine dei pannelli e lavorazione della grafica](../development/alfred-vertical-src/tools/retrodeck/README.md)

**AirPlay.** Da un dispositivo compatibile sulla stessa rete seleziona il ricevitore per inviare musica o duplicare lo schermo. Il display verticale riserva un’area al video. Durante il mirroring Alfred sospende le altre viste che usano il decoder.

## Podcast, dalla ricerca alla ripresa

| Sorgenti e cataloghi | Puntata in riproduzione |
|:---:|:---:|
| <img src="images/podcast.png" width="230" alt="Cataloghi podcast abilitabili e collezione OPML di esempio"> | <img src="images/musica.png" width="230" alt="Elenco puntate e lettore con posizione e salti da quindici secondi"> |

In **Impostazioni → Podcast** abilita i cataloghi che vuoi interrogare o aggiungi l’URL del tuo feed RSS o della raccolta OPML. Apple Podcasts, Podcast Index, gPodder e Sepia Search contribuiscono alla ricerca. Apri un programma per leggere descrizione ed episodi. Il cuore lo salva tra i preferiti. **Ultime uscite** ordina le puntate datate dei programmi salvati. Il numero predefinito è 24. La cache conserva i risultati verificati anche durante un’interruzione del catalogo. [Cataloghi, account, preferiti e cache](../development/alfred-vertical-src/web/home-companion-podcasts/README.md)

Tocca una puntata per ascoltarla. Per i file che supportano il posizionamento puoi trascinare la barra o avanzare e retrocedere di 15 secondi. **RSS video** raccoglie le trasmissioni che pubblicano un video riproducibile nel feed. Tornando alla Home, il video continua come audio. Toccando il lettore compatto si torna al video nella stessa posizione. Il percorso verificato usa MP4 H.264 e audio compatibile. Le dirette, i flussi cifrati e le pagine web che incorporano un player richiedono altre modalità di visione. [Codec, PeerTube, interruzioni e ripresa](../development/alfred-vertical-src/web/home-companion-podcast-video/README.md)

**YouTube Music (Free)** richiede l’omonimo provider in Music Assistant. Su Home Assistant OS l’amministratore può configurare in Impostazioni la chiave SSH dedicata per il recupero del provider. L’accesso va autorizzato separatamente dal QR di Home Assistant. La disponibilità dei video YouTube rimane sperimentale e cambia per episodio. Spotify richiede un provider configurato. [Procedura e limiti per server e permessi](../development/alfred-vertical-src/docs/settings-and-diagnostics.md)

## Frigate, camera integrata e schermo

| Stato dello stream Frigate | Risveglio dello schermo |
|:---:|:---:|
| <img src="images/frigate.png" width="230" alt="Verifica indirizzo, collegamento RTSP e immagini ricevute"> | <img src="images/movimento.png" width="230" alt="Scelta fra movimento generico e persone, con sensibilità"> |

**Frigate** mostra sul Lenovo uno stream di rete. In **Impostazioni → Frigate** inserisci l’indirizzo o usa la procedura di scoperta, seleziona lo stream e regola frequenza e buffer. Birdseye richiede il restream abilitato sul proprio server. **Altro → Frigate** distingue errore di indirizzo, collegamento RTSP e immagini decodificate. Il passaggio dal podcast video alla telecamera condivide il decoder del Lenovo. [Impostazioni e diagnosi](../development/alfred-vertical-src/FORK.md#native-frigate-setup-and-diagnostics)

**Camera del Lenovo.** Il proxy compatibile ESPHome pubblica la camera locale, il movimento e i sensori/controlli implementati dal dispositivo. Aggiungi in HA il dispositivo scoperto sulla rete. L’entità camera offre istantanee e vista MJPEG. Con l’otturatore chiuso il proxy mostra la camera indisponibile. Il proxy Bluetooth inoltra le osservazioni BLE a Home Assistant. [Acquisizione, privacy e limiti](../development/alfred-vertical-src/web/home-companion-motion/README.md)

**Movimento, luminosità e standby.** Lo schermo può riattivarsi per movimento o soltanto quando il rilevatore locale riconosce una persona. Scegli la sensibilità in Impostazioni. La luminosità automatica usa il sensore ambientale. Si possono regolare attenuazione e spegnimento per inattività e riattivare lo schermo al tocco. Durante la visione il player gestisce l’inattività per mantenere l’immagine visibile.

**Wi-Fi.** Scegli una rete rilevata e inserisci la sua password dal touchscreen. NetworkManager conserva il profilo. Se un cambio fallisce, il servizio tenta di recuperare la connessione precedente. Le reti enterprise richiedono un profilo di sistema già predisposto. [Reti supportate e recupero](../development/alfred-vertical-src/web/home-companion-wifi/README.md)

## Capire un avviso

All’avvio **Connessione in corso** accompagna il primo controllo. In **Altro**, il rosso segnala un guasto e ha precedenza sul giallo, che indica una configurazione incompleta o una verifica richiesta. Una funzione sana o disattivata esplicitamente lascia l’icona libera. In caso di problema, la scorciatoia apre la stessa pagina delle Impostazioni. [Stati di salute e recupero](../development/alfred-vertical-src/docs/settings-and-diagnostics.md)

### Risorse facoltative configurate dall’amministratore

Per meteo, lista della spesa e regola automatica Non disturbare, l’amministratore può scegliere le entità dal registro di **Home Assistant → Impostazioni → Dispositivi e servizi → Entità**. I rispettivi riferimenti appartengono alla configurazione privata di quella unità. Nella versione 0.2.0 la selezione di queste tre risorse richiede la configurazione di servizio. Il selettore touch è disponibile per i calendari.

| Risorsa | Riferimento nella configurazione privata |
|---|---|
| Meteo | In `/etc/home-companion/home-companion.toml`, sezione `[weather]`, imposta `entity` con l’ID di una tua entità `weather.*`. |
| Lista della spesa | Seleziona un’entità `todo.*` autorizzata. Imposta `shopping` in `[lists]` sia nel file del corpo sia in `/etc/home-companion/brain.toml` per schermo e voce. |
| Regola silenziosa della casa | In `[do_not_disturb]` indica il sensore binario sorgente e un’entità di stato separata per il report. La durata del comando manuale si sceglie sullo schermo. |

Riavvia i servizi interessati dopo la scelta e ricontrolla i riferimenti se trasferisci il dispositivo su un altro server. Le impostazioni vuote lasciano inattive queste associazioni.
