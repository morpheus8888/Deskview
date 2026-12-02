# Come è composto il progetto

| Percorso | Contenuto |
|---|---|
| `install.py`, `thinksmart/` | Dialogo IT/EN, identificazione Android, preparazione Linux, backup, costruzione immagine, verifica e ripristino. |
| `scripts/configure-root.py`, `scripts/customize.sh` | Configurazione di una nuova unità a partire dalle risposte della sessione. |
| `development/alfred-vertical-src/` | Workspace Rust, interfaccia Slint, personaggio, integrazione HA facoltativa, worker podcast e radio, helper nativi video, Wi-Fi e movimento. |
| `development/thinksmart-view-debian/`, `development/thinksmart-camera-port/` | Builder Debian, ricette driver e sorgente della camera. |
| `development/bt-proxy-lux-src/`, `development/squeezelite-unified-src/`, `development/patches/` | Estensioni del proxy, modifiche del ricevitore e patch hardware. |
| `development/thinksmart-debug/` | Registrazione limitata dei messaggi kernel per distinguere un riavvio del sistema da quello di un servizio. |

## Provare il progetto da un checkout

```sh
./avvia.sh --demo --lang en
python3 -m unittest discover -s tests -v
python3 scripts/package.py
```

Per compilare Alfred dal sorgente entra in `development/alfred-vertical-src`. Il manifest Cargo e il lockfile descrivono il workspace. Esegui `crates/wakeword/tools/fetch-tflm.sh` per recuperare i sorgenti di build fissati, poi segui i requisiti nativi e il comando ARM64 con le feature fbdev e GPU. Il pacchetto Linux distribuito contiene già gli eseguibili. [Build del fork](../development/alfred-vertical-src/FORK.md#build) · [Runtime video](../development/alfred-vertical-src/web/home-companion-podcast-video/README.md)

## Cosa succede dopo il clic

Il pacchetto Debian registra la voce nel menu Applicazioni. La verifica Android richiede soltanto ADB. Quando scegli una conversione, il preparatore legge gli URL e gli SHA-256 da `thinksmart/board-inputs.json`. Scarica il bootstrap di rickx, il pacchetto kernel postmarketOS, lk2nd e il programmatore della scheda. Sul PC estrae con debugfs il firmware del Lenovo e il profilo audio. Conserva lo spazio utente del ramdisk del bootstrap, sostituisce i moduli con quelli del kernel 7.1.3 e prepara gli archivi per il builder Debian. Ogni sessione genera chiavi, configurazione Wi-Fi e immagine proprie. Il backup e la calibrazione appartengono all’unità collegata.

La preparazione pubblica e il pacchetto completo del laboratorio usano due ramdisk diversi. Quello del laboratorio proviene dal dispositivo convertito in precedenza. La verifica dei due percorsi è descritta nella [scheda di collaudo](verifica.md).

## Manutenzione della release

`scripts/package.py` legge soltanto i percorsi in `release-files.txt` per creare l’archivio sorgente. In un checkout di manutenzione completo, `python3 scripts/package.py --offline` verifica il payload e produce l’archivio locale. `python3 scripts/package-linux.py` crea il pacchetto per il gestore applicazioni. Per il pacchetto pubblico il builder rimuove archivi della scheda, loader e modelli con condizioni da rivedere. Le sorgenti di build e le note di attribuzione accompagnano gli eseguibili della release su GitHub.

Per assemblare nuovamente un payload locale con eseguibili già verificati, usa `scripts/prepare-local.py --verified-runtime DIR --podcast-video-helper FILE --youtube-video-tools DIR --output DEST/payload` da un checkout di manutenzione con il payload base. La directory degli eseguibili deve corrispondere al manifesto del 28 novembre. Per un’altra build usa il normale percorso ARM64 da sorgente. I file prodotti in `private/`, le chiavi e le immagini personalizzate rimangono locali.

Dopo il primo avvio verificato, `python3 scripts/device-access.py --session "/percorso/della/sessione" status` usa il nome generato per il Lenovo, la chiave SSH e il record host di quella sessione.
