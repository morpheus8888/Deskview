# Alfred sul Lenovo ThinkSmart View

Un ThinkSmart View in verticale, accanto al letto o sulla scrivania. Dalla Home si vede il prossimo impegno, si riprende un podcast o si apre la dashboard di Home Assistant. Con il microfono chiuso restano utilizzabili lo schermo, la radio e i comandi touch.

| Home e agenda | Radio RetroDeck | Calendari personali |
|:---:|:---:|:---:|
| <img src="docs/images/home.png" width="220" alt="Orologio, appuntamento e lettore compatto sulla Home"> | <img src="docs/images/radio.png" width="220" alt="Radio con manopola e tasti di preselezione"> | <img src="docs/images/calendari.png" width="220" alt="Selezione dei calendari disponibili per un account di esempio"> |

Schermate dell’applicazione con dati di prova. Il progetto adatta **Home Companion** di Andrea Mattera alla disposizione verticale e ne prepara l’installazione su Debian. [Progetto originale](https://github.com/m0s4ik/home-companion) · [Guida illustrata alle funzioni](docs/funzioni.md) · [Crediti e licenze](CREDITS.md) · [English](README.en.md)

## Installa da Linux

**[Scarica ThinkSmart Installer per Debian/Ubuntu, PC Intel o AMD a 64 bit](https://github.com/morpheus8888/thinksmart-installer/releases/download/v0.2.0/thinksmart-installer_0.2.0_amd64.deb)**

1. Apri il file scaricato con il gestore dei pacchetti e scegli **Installa**.
2. Dal menu delle applicazioni apri **ThinkSmart Installer**. Scegli Italiano o English. La guida si apre in un terminale e presenta una domanda alla volta.
3. Per iniziare scegli **Verifica compatibilità Android**. Collega l’alimentatore e un cavo USB-A → USB-C **dati**, attiva Debug USB sul Lenovo e autorizza il PC sullo schermo. L’identificazione richiede Android originale, il modello **CD-18781Y** e il pannello Himax.
4. Scegli **Converti** quando sei pronto. Servono Internet, privilegi amministrativi e **almeno 31 GiB liberi** sul volume di lavoro. La procedura scarica circa 1 GiB di bootstrap postmarketOS e prepara sul PC i file della scheda. Inserisci il tuo Wi-Fi e l’indirizzo HTTP locale di Home Assistant. Per configurare Frigate in seguito, premi Invio al relativo indirizzo.
5. Segui sullo schermo il passaggio a EDL. Il display nero è previsto. L’installer verifica una copia integrale di Android e prepara l’immagine prima di chiederti di confermare con il numero di serie. **Questa conferma autorizza la sostituzione di Android e dei suoi dati.**
6. Al primo avvio, apri Home Assistant sul Lenovo. Dal telefono inquadra il QR e autorizza il tuo account. Segui **Impostazioni** per calendari, podcast, voce e servizi della tua rete.

![Menu iniziale dell’installer con verifica, conversione e ripristino](docs/images/installer.png)

Il percorso grafico di avvio è disponibile per Linux. Windows nativo e WSL non sono stati collaudati per USB/EDL. La variante FocalTech e gli apparecchi sui quali Android non permette di identificare la scheda restano esclusi.

## Backup e ripristino

Il pacchetto Linux conserva le sessioni in `/var/lib/thinksmart-installer/sessions/`. Il backup Android misura **7.818.182.656 byte**. Conserva una copia privata dell’intera sessione su un altro disco, insieme alle chiavi di manutenzione. Dopo un’interruzione del flash, rientra in EDL e scegli **Ripristina Android**. Il programma richiede il backup della stessa unità e una seconda conferma con il seriale.

## Prima di convertire un secondo dispositivo

La versione **0.2.0 è una release di collaudo**. Sul Lenovo già convertito sono stati verificati il programma ARM64, configurazioni indipendenti e il supporto del lettore video. La conversione partendo da un secondo Lenovo Android, il primo avvio a freddo con il ramdisk ricostruito dal pacchetto pubblico e il ripristino fisico integrale restano da collaudare. I risultati e i limiti sono nella [scheda di verifica](docs/verifica.md).

## Per chi lavora sui sorgenti

Dal checkout si possono eseguire dimostrazione e test senza accedere all’USB. Per una conversione da Android scarica il pacchetto Linux sopra.

```sh
./avvia.sh --demo --lang it
python3 -m unittest discover -s tests -v
```

[Struttura dei sorgenti e preparazione delle release](docs/sviluppo.md)
