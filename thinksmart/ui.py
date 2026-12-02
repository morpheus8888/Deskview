# SPDX-License-Identifier: GPL-3.0-or-later
"""Bilingual terminal presentation. Importing this module performs no I/O."""
from pathlib import Path
import builtins
import getpass
import json
import os
import shutil
import sys
import textwrap

LANGUAGE_PROFILES = json.loads((Path(__file__).parent / 'languages.json').read_text())
_language = 'it'
_catalog = {}
_replacements = []


def set_language(language):
    global _language, _catalog, _replacements
    if language not in LANGUAGE_PROFILES:
        raise ValueError('Unsupported language: ' + language)
    catalog = {} if language == 'it' else json.loads(
        (Path(__file__).parent / 'locales' / (language + '.json')).read_text())
    _language = language
    _catalog = catalog
    _replacements = sorted(catalog.items(), key=lambda pair: len(pair[0]), reverse=True)


def get_language():
    return _language


def tr(text):
    if _language == 'it' or not isinstance(text, str):
        return text
    if text in _catalog:
        return _catalog[text]
    # Dynamic status lines contain numeric sizes, paths or hardware identifiers.
    # Translate their fixed fragments without changing the underlying configuration.
    for source, translation in _replacements:
        if source in text:
            text = text.replace(source, translation)
    return text


def say(*values, **kwargs):
    builtins.print(*(tr(value) for value in values), **kwargs)


def read(prompt=''):
    return builtins.input(tr(prompt))


def secret(prompt):
    return getpass.getpass(tr(prompt))


def choose_language(requested=None):
    if requested:
        set_language(requested)
        return
    locale = os.environ.get('LC_ALL') or os.environ.get('LC_MESSAGES') or os.environ.get('LANG', '')
    base = locale.lower().split('.')[0].replace('-', '_').split('_')[0]
    default = base if base in LANGUAGE_PROFILES else 'en'
    if not sys.stdin.isatty():
        set_language(default)
        return
    codes = list(LANGUAGE_PROFILES)
    builtins.print('\nLingua / Language')
    for index, code in enumerate(codes, 1):
        builtins.print(f"  {index}. {LANGUAGE_PROFILES[code]['name']}")
    while True:
        answer = builtins.input(f'Scelta / Choice [{codes.index(default) + 1}]: ').strip().casefold()
        for index, code in enumerate(codes, 1):
            if (not answer and code == default) or answer in (str(index), code, LANGUAGE_PROFILES[code]['name'].casefold()):
                set_language(code)
                return
        builtins.print(' / '.join(codes))


def stage(number, title, body=''):
    width = max(44, min(78, shutil.get_terminal_size((78, 24)).columns))
    colored = sys.stdout.isatty() and not os.environ.get('NO_COLOR')
    start, end = ('\033[1;36m', '\033[0m') if colored else ('', '')
    progress = '#' * number + '-' * (8 - number)
    heading = f'[{number}/8] {tr(title)}'
    lines = textwrap.wrap(heading, width - 4) or ['']
    builtins.print('\n' + start + '+' + '-' * (width - 2) + '+')
    for line in lines:
        builtins.print('| ' + line.ljust(width - 4) + ' |')
    builtins.print('| ' + f'[{progress}]'.ljust(width - 4) + ' |')
    builtins.print('+' + '-' * (width - 2) + '+' + end)
    for paragraph in tr(body).split('\n'):
        if not paragraph:
            builtins.print()
            continue
        builtins.print(textwrap.fill(paragraph, width=width, subsequent_indent='   '))


def confirmation_word(action):
    return LANGUAGE_PROFILES[_language]['confirm_' + action]


ANDROID_GUIDE = '''1. Alimenta il Lenovo con il suo alimentatore e lascialo avviare in Android.
2. Collega un cavo USB-A del PC alla porta USB-C del Lenovo. Serve un cavo che trasmetta dati; la porta USB-C non alimenta il Lenovo.
3. Se il firmware rende accessibili le impostazioni Android, cerca Informazioni sul dispositivo e Numero build. Tocca Numero build sette volte, poi apri Opzioni sviluppatore e abilita Debug USB. I nomi e i percorsi possono variare con il firmware.
4. Tieni lo schermo sbloccato. Quando compare Consentire debug USB?, autorizza questo PC sul Lenovo.
5. Lascia Android acceso: il programma controllerà prima il modello e il display. Il passaggio alla modalità EDL viene dopo.
Se i menu Android sono nascosti o il PC non può essere autorizzato, questa versione si ferma: non aggira il firmware e non presume la compatibilità.'''

EDL_GUIDE = '''1. Lascia il cavo USB-A → USB-C collegato e scollega l’alimentazione del Lenovo.
2. Tieni premuti contemporaneamente Volume + e Volume −.
3. Continuando a tenere premuti i tasti, ricollega l’alimentatore.
4. Attendi 5–10 secondi, poi rilascia entrambi i tasti.
5. Lo schermo deve rimanere nero: in modalità EDL è normale. Il programma controlla automaticamente la presenza USB Qualcomm.
Se non viene rilevato, controlla che il cavo trasmetta dati e ripeti la sequenza. Non devi digitare comandi USB.'''

CONFIG_GUIDE = '''Scegli lingua di Deskview, Wi-Fi, nome del dispositivo e indirizzo Home Assistant. Puoi configurare Frigate anche dopo il primo avvio.
Il programma preparerà Debian e vi aggiungerà Deskview, i driver e i servizi. Sul Lenovo verrà scritta un’unica immagine completa, senza una seconda installazione manuale.
La lingua dell’installer e quella di Deskview possono essere diverse.'''

BACKUP_GUIDE = '''Il programma legge tutta la memoria Android e salva il backup sul PC. Controlla dimensione, identità, checksum e riletture indipendenti.
Lascia alimentazione e USB collegati. Questa fase non scrive sul Lenovo e può richiedere alcuni minuti.'''

IMAGE_GUIDE = '''Preparo Debian e installo Deskview, interfaccia verticale, audio, camera e sensori. Scarico automaticamente i componenti necessari.
Il Lenovo resta in attesa in EDL e non è ancora stato modificato. I dettagli sono nel registro privato build.log. Se la preparazione fallisce, il programma si ferma prima del flash.'''

CONFIRM_GUIDE = '''L’immagine è pronta. Leggi l’elenco delle operazioni e conferma con il numero di serie visualizzato.
La conversione cancellerà Android e i suoi dati. Il backup verificato rimarrà sul PC per il ripristino.'''

FLASH_GUIDE = '''Scrivo calibrazione, partizioni, sistema completo e avvio nell’ordine previsto. Ogni scrittura viene riletta e confrontata.
Mantieni collegati alimentazione e USB fino al messaggio di completamento. In caso di errore la procedura si interrompe e il backup resta disponibile.'''

FIRST_BOOT_GUIDE = '''Il Lenovo si riavvia automaticamente e prova a collegarsi al Wi-Fi scelto. Il programma attende e controlla i servizi.
Quando compare Deskview, apri Home Assistant e completa il collegamento tramite QR. Mantieni il Lenovo alimentato. Puoi scollegare il cavo USB dopo il messaggio che conferma la conclusione del flash.'''
