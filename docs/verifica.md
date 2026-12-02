# Collaudo della versione 0.2.0

## Sul Lenovo già convertito · 2 dicembre 2026

Il programma ARM64 ha letto due nuove configurazioni scritte dall’installer in directory isolate. Una usava inglese, un server con nome DNS e Frigate disattivato. L’altra usava italiano, un server su porta diversa e uno stream RTSP con percorso arbitrario. Entrambe hanno superato `check-config`. La dashboard iniziale era `/`, i lettori avevano MAC distinti e nessuna entità musicale preassegnata. Il test di scoperta ha accettato l’identità completa del ricevitore e respinto le corrispondenze parziali. Anche il controllo GStreamer del lettore video è riuscito.

Il kernel ricavato dall’APK pubblico ha lo stesso SHA-256 del kernel in esecuzione sul dispositivo. In un ambiente ARM64 isolato sul Lenovo sono stati controllati i quattro script init del ramdisk ricostruito, la disponibilità di kpartx, blkid e switch_root e la risoluzione di un modulo del kernel. Questo controllo precede il montaggio reale delle partizioni al boot.

| Verifica temporanea sul Lenovo | Byte liberi prima | Byte liberi dopo | Stato del servizio |
|---|---:|---:|---|
| Due installazioni indipendenti e lettore video | 3.852.775.424 | 3.852.775.424 | Attivo, 0 riavvii automatici |
| Kernel e primo ambiente di avvio da fonti pubbliche | 3.852.713.984 | 3.852.713.984 | Attivo, 0 riavvii automatici |
| Pacchetto finale, due lingue e Home 800 × 1280 | 3.852.632.064 | 3.852.632.064 | Attivo, 0 riavvii automatici |

Il collaudo finale ha verificato gli SHA-256 dei tre eseguibili ARM64 e del lettore video. In due directory di stato nuove, l’app ha caricato inglese e italiano dai file della release. Sono passati i controlli GStreamer audio/video e i tre test di configurazione e scoperta. La Home è stata renderizzata con audio simulato. Nelle prove preliminari sono stati corretti il percorso della libreria Vosk e il backend audio del banco di prova. Lo spazio libero è rimasto invariato anche dopo la pulizia delle prove interrotte.

Ogni verifica ha rimosso la propria directory temporanea. La configurazione domestica e le partizioni del Lenovo non hanno richiesto modifiche.

## Sul PC

La suite Rust offline ha eseguito 365 test sul corpo dell’applicazione e sul brain, con un test EGL ignorato. Comprende le scelte dei calendari fra utenti e server diversi, il recupero dopo il riavvio, le priorità della diagnostica, le scadenze di Non disturbare e la gestione dei player. I test Home Assistant comunicano con servizi simulati su loopback.

I 42 test Python dell’installer verificano fra l’altro la variante Android, le due lingue, il disco GPT, la conservazione delle partizioni personali e l’interruzione del flash simulato. Le scritture del simulatore si fermano quando la rilettura diverge o la conferma non corrisponde al seriale.

## Cosa resta da misurare

- Conversione completa da Android originale su una seconda unità Himax, primo avvio a freddo del pacchetto Linux e ripristino fisico del backup.
- Video HLS PeerTube su più server e disponibilità del video YouTube su reti indipendenti. Un errore intermittente del decoder Venus è stato osservato sul Lenovo durante l’uso della camera.
- Installazione SSH assistita del provider YouTube Music (Free) su un Home Assistant OS appena configurato. La registrazione della chiave resta un passaggio separato dal login QR.
