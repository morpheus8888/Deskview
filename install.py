#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Interactive Linux installer. No hardware is accessed without an explicit action."""
from pathlib import Path
import argparse
import contextlib
import datetime
import fcntl
import getpass
import hashlib
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
import urllib.parse

if sys.version_info < (3, 11):
    raise SystemExit('Serve Python 3.11+ / Python 3.11+ is required.')
from thinksmart import __version__
from thinksmart import ui
from thinksmart.ui import say as print, read as input
from thinksmart.common import ROOT, frigate_url, ha_url, run, sha256, verify_payload, write_json, write_private
from thinksmart.gpt import DISK_BYTES, SECTOR, TOTAL, TAIL, encode, from_disk, parse, require, transformed, validate_stock


def ask(label, default=None, validator=None, secret=False):
    while True:
        prompt = label + (f' [{default}]' if default else '') + ': '
        value = ui.secret(prompt) if secret else input(prompt)
        value = value if value else (default or '')
        try:
            return validator(value) if validator else value
        except ValueError as error:
            print('  ' + str(error))


def yes(label):
    return input(label + ' [s/N]: ').strip().lower() in ('s', 'si', 'sì', 'y', 'yes')


def host_check():
    require(sys.platform == 'linux', 'Questa versione richiede un PC Debian/Ubuntu Linux')
    values = {}
    for line in Path('/etc/os-release').read_text().splitlines():
        if '=' in line:
            key, value = line.split('=', 1)
            values[key] = value.strip('"')
    require(any(x in (values.get('ID', '') + ' ' + values.get('ID_LIKE', '')).split()
                for x in ('debian', 'ubuntu')), 'Versione iniziale per Debian/Ubuntu Linux')


def root_needed(selection):
    if os.geteuid() != 0:
        print('Il programma richiede privilegi amministrativi per USB e preparazione dell’immagine.', flush=True)
        os.execvp('sudo', ['sudo', '--', sys.executable, str(ROOT / 'install.py'), *sys.argv[1:], '--action', selection, '--lang', ui.get_language()])


def dependencies(check_only=False):
    commands = {'adb': 'adb', 'ssh-keygen': 'openssh-client', 'ssh': 'openssh-client',
                'lsusb': 'usbutils', 'python3': 'python3', 'sfdisk': 'fdisk',
                'losetup': 'util-linux', 'e2fsck': 'e2fsprogs', 'debootstrap': 'debootstrap',
                'pigz': 'pigz', 'qemu-aarch64-static': 'qemu-user-static'}
    if check_only:
        commands = {'adb': 'adb'}
    missing = {pkg for command, pkg in commands.items() if not shutil.which(command)}
    for pkg in (() if check_only else ('python3-venv', 'binfmt-support', 'libusb-1.0-0')):
        if subprocess.run(['dpkg-query', '-W', '-f=${Status}', pkg],
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout != b'install ok installed':
            missing.add(pkg)
    if missing:
        print('Preparo sul PC questi strumenti: ' + ', '.join(sorted(missing)))
        require(yes('Installarli automaticamente?'), 'Preparazione annullata')
        run(['apt-get', 'update', '-q'])
        run(['apt-get', 'install', '-y', '--no-install-recommends', *sorted(missing)])


@contextlib.contextmanager
def usb_transport():
    active = subprocess.run(['systemctl', 'is-active', '--quiet', 'ModemManager.service'],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0
    if active:
        print('Sospendo temporaneamente ModemManager per evitare conflitti USB.')
        run(['systemctl', 'stop', 'ModemManager.service'])
    try:
        yield
    finally:
        if active:
            subprocess.run(['systemctl', 'start', 'ModemManager.service'], check=False,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def edl_command(private):
    env = private / 'edl-venv'
    if not (env / 'ready.json').exists():
        print('Preparo il collegamento USB Qualcomm…', flush=True)
        run(['python3', '-m', 'venv', env])
        with (private / 'tools-setup.log').open('w') as log:
            subprocess.run([str(env / 'bin/pip'), 'install', '-r', str(ROOT / 'payload/edl/requirements.txt')],
                           stdout=log, stderr=subprocess.STDOUT, check=True)
        write_json(env / 'ready.json', {'requirements': sha256(ROOT / 'payload/edl/requirements.txt')})
    record = json.loads((env / 'ready.json').read_text())
    require(record['requirements'] == sha256(ROOT / 'payload/edl/requirements.txt'),
            'Gli strumenti appartengono a un’altra versione: usa una nuova cartella privata')
    return [env / 'bin/python', ROOT / 'payload/edl/edl.py']


def guided_android():
    from thinksmart.android import connection_state, probe
    ui.stage(1, 'Collegamento Android e autorizzazione USB', ui.ANDROID_GUIDE)
    input('Premi Invio per controllare il collegamento Android… ')
    messages = {
        'missing': 'Nessun dispositivo Android rilevato. Controlla alimentazione, cavo dati e Debug USB.',
        'unauthorized': 'Il Lenovo attende l’autorizzazione. Guarda il suo schermo, sbloccalo e accetta Consentire debug USB?.',
        'offline': 'Il collegamento Android è offline. Scollega e ricollega il cavo dati e controlla lo schermo.',
        'multiple': 'Sono collegati più dispositivi Android. Lascia collegato soltanto il Lenovo da verificare.',
    }
    while True:
        state = connection_state()
        if state == 'ready':
            print('Collegamento Android autorizzato.')
            return probe()
        print(messages.get(state, 'Collegamento Android non pronto.'))
        require(yes('Riprovare dopo aver autorizzato il PC o corretto il collegamento?'),
                'Preparazione annullata')


def enter_edl(adb_serial=None):
    from thinksmart.edl import usb_count
    ui.stage(3, 'Modalità USB di installazione (EDL)')
    if usb_count() == 1:
        print('Modalità EDL rilevata. Lo schermo nero è previsto.')
        return
    if adb_serial and yes('Riavviare automaticamente il Lenovo verificato in modalità installazione?'):
        try:
            run(['adb', '-s', adb_serial, 'reboot', 'edl'])
            for _ in range(30):
                if usb_count() == 1:
                    print('Modalità EDL rilevata. Lo schermo nero è previsto.')
                    return
                time.sleep(1)
        except (OSError, subprocess.SubprocessError):
            print('Riavvio EDL automatico non disponibile: segui la procedura con i tasti.')
    while True:
        ui.stage(3, 'Modalità USB di installazione (EDL)', ui.EDL_GUIDE)
        input('Premi Invio quando hai completato questi passaggi… ')
        if usb_count() == 1:
            print('Modalità EDL rilevata. Lo schermo nero è previsto.')
            return
        print('Dispositivo EDL assente o più di un dispositivo collegato')
        require(yes('Riprovare dopo aver controllato cavo e tasti?'), 'Preparazione annullata')


def settings(serial):
    ui.stage(2, 'Configurazione del nuovo dispositivo', ui.CONFIG_GUIDE)
    def nonempty(value):
        require(0 < len(value.encode()) <= 32 and not any(c in value for c in '\0\r\n'), 'Nome Wi-Fi non valido (1–32 byte)')
        return value
    def password(value):
        require(8 <= len(value) <= 63 or bool(re.fullmatch('[a-fA-F0-9]{64}', value)),
                'Serve una password WPA/WPA2 personale di 8–63 caratteri oppure una PSK esadecimale')
        require(not any(c in value for c in '\0\r\n'), 'Password non valida')
        return value
    def country(value):
        require(bool(re.fullmatch('[A-Za-z]{2}', value)), 'Inserisci due lettere, per esempio IT')
        return value.upper()
    def zone(value):
        p = Path('/usr/share/zoneinfo') / value
        require(not Path(value).is_absolute() and '..' not in Path(value).parts and p.is_file(), 'Fuso orario non valido')
        return value
    def language(value):
        require(value in ui.LANGUAGE_PROFILES, ui.tr('Scegli') + ' ' + '/'.join(ui.LANGUAGE_PROFILES))
        return value
    def name(value):
        require(1 <= len(value) <= 48 and not any(ord(c) < 32 for c in value), 'Nome non valido')
        return value
    locale_name = os.environ.get('LC_ALL') or os.environ.get('LANG', '')
    territory = re.search(r'_([A-Za-z]{2})(?:[.@]|$)', locale_name)
    zone_path = Path('/etc/localtime').resolve()
    zone_root = Path('/usr/share/zoneinfo')
    local_zone = str(zone_path.relative_to(zone_root)) if zone_path.is_relative_to(zone_root) else 'UTC'
    suffix = hashlib.sha256(serial.encode()).hexdigest()[:6]
    result = {'serial': serial, 'hostname': 'thinksmart-' + suffix,
              'name': ask('Nome del dispositivo', 'ThinkSmart', name),
              'language': ask(ui.tr('Lingua di Deskview') + ' (' + '/'.join(ui.LANGUAGE_PROFILES) + ')', ui.get_language(), language),
              'country': ask('Paese Wi-Fi', territory[1].upper() if territory else None, country),
              'timezone': ask('Fuso orario', local_zone, zone),
              'ssid': ask('Nome rete Wi-Fi', validator=nonempty),
              'psk': ask('Password Wi-Fi', validator=password, secret=True)}
    print('Home Assistant: usa l’indirizzo HTTP della rete locale. Il client nativo attuale non supporta HTTPS.')
    result['ha_url'] = ask('Link Home Assistant', validator=ha_url)
    def stream_url(value):
        require(urllib.parse.urlsplit(value).scheme in ('rtsp', 'rtsps'), 'Inserisci un URL RTSP completo')
        return frigate_url(value)

    def camera_input(value):
        if value:
            frigate_url(value)
        return value

    camera = ask('Link Frigate o RTSP (Invio per disattivare)', validator=camera_input)
    camera_base = urllib.parse.urlsplit(camera).scheme in ('http', 'https')
    result['frigate_url'] = frigate_url(camera) if camera else ''
    if camera_base:
        print('Il server Frigate può pubblicare più stream. Scegli il percorso e la porta RTSP configurati sul tuo server.')
        result['frigate_url'] = ask('URL RTSP dello stream', result['frigate_url'], stream_url)
    if not result['frigate_url']:
        return result
    parsed = urllib.parse.urlsplit(result['frigate_url'])
    if parsed.username:
        # A pasted credential already stays in the terminal's own input history only.
        print('Le credenziali RTSP saranno salvate soltanto nella configurazione privata.')
    elif yes('Lo stream RTSP richiede utente e password?'):
        user = ask('Utente RTSP')
        password_value = ask('Password RTSP', secret=True)
        netloc = urllib.parse.quote(user, safe='') + ':' + urllib.parse.quote(password_value, safe='') + '@' + parsed.netloc
        result['frigate_url'] = urllib.parse.urlunsplit(parsed._replace(netloc=netloc))
    return result


def check_network(config):
    print('Verifico che Home Assistant e il flusso Frigate siano raggiungibili dal PC…')
    for key, port in (('ha_url', 80), ('frigate_url', 554)):
        if not config.get(key):
            continue
        parsed = urllib.parse.urlsplit(config[key])
        try:
            with socket.create_connection((parsed.hostname, parsed.port or port), timeout=5):
                pass
        except OSError:
            require(yes('Un servizio non risponde. Continuare sapendo che sul Lenovo andrà verificato?'),
                    'Configurazione interrotta prima di qualsiasi scrittura')


def plan(table, image, boot):
    new = transformed(table)
    print('\nLa conversione sostituisce Android e cancella applicazioni e dati utente.\n'
          'Il backup completo rimane sul PC. Calibrazione, modem e identità di questo Lenovo vengono conservati.\n'
          'Operazioni previste, ciascuna seguita da rilettura e confronto:')
    for name in TAIL:
        p = new.by_name(name)
        print(f'  edl ws {p.start} <copia privata {name}>  ({p.size} settori)')
    print(f'  edl ws {TOTAL - 33} <GPT secondaria>\n  edl ws 0 <GPT primaria>')
    print(f'  edl ws {new.by_name("system").start} <sistema completo>\n'
          f'  edl ws {new.by_name("boot").start} <lk2nd>\n'
          '  edl reset --resetmode=reset')
    return new


def flash(edl, table, image, session):
    from thinksmart.image import check_boot, check_image
    new = transformed(table)
    image = Path(image)
    check_image(image, new.by_name('system').size)
    boot_source = ROOT / 'payload/hardware/lk2nd.img'
    check_boot(boot_source, table.by_name('boot').size * SECTOR)
    edl.validate_backup()
    require(edl.table() == table, 'La tabella del Lenovo è cambiata: annullo')
    image_hash = sha256(image)
    planned = json.loads((session / 'image.json').read_text())
    require(planned['sha256'] == image_hash and planned['settings_sha256'] == sha256(session / 'settings.json'),
            'L’immagine o la configurazione è cambiata dopo la preparazione')
    ui.stage(6, 'Riepilogo e conferma', ui.CONFIRM_GUIDE)
    plan(table, image, boot_source)
    phrase = ui.confirmation_word('convert') + ' ' + edl.serial
    require(input('\nPer autorizzare ESATTAMENTE queste operazioni digita ' + phrase + ': ').strip()
            == phrase, 'Conversione non autorizzata')
    backup = edl.validate_backup()
    edl.windows = [(0, 34), (TOTAL - 33, TOTAL),
                   (table.by_name('boot').start, table.by_name('boot').start + table.by_name('boot').size),
                   (new.by_name('system').start, TOTAL - 33)]
    write_json(session / 'progress.json', {'phase': 'writing', 'serial': edl.serial})
    edl.authorized = True
    ui.stage(7, 'Installazione e verifica delle scritture', ui.FLASH_GUIDE)
    with backup.open('rb') as f:
        for name in TAIL:
            old, target = table.by_name(name), new.by_name(name)
            f.seek(old.start * SECTOR)
            data = f.read(old.size * SECTOR)
            require(len(data) == old.size * SECTOR, 'Backup troncato durante la lettura')
            file = session / (name + '-relocated.bin')
            file.write_bytes(data)
            edl.write_verified(target.start, file, name + ' personale')
    primary, secondary = encode(new)
    for path, data, start, label in ((session / 'new-backup.bin', secondary, TOTAL - 33, 'GPT secondaria'),
                                    (session / 'new-primary.bin', primary, 0, 'GPT primaria')):
        path.write_bytes(data)
        edl.write_verified(start, path, label)
    require(edl.table() == parse(primary, secondary), 'GPT finale non corrispondente')
    edl.write_verified(new.by_name('system').start, image, 'Sistema completo')
    data = boot_source.read_bytes()
    boot = session / 'lk2nd-padded.bin'
    boot.write_bytes(data + bytes((-len(data)) % SECTOR))
    edl.write_verified(new.by_name('boot').start, boot, 'Avvio lk2nd')
    write_json(session / 'progress.json', {'phase': 'flashed', 'serial': edl.serial,
               'system_sha256': image_hash})
    edl.call(['reset', '--resetmode=reset'], timeout=60)
    edl.authorized = False
    print('Puoi ora scollegare il cavo USB; lascia il Lenovo alimentato.')


def first_boot(session, config):
    ui.stage(8, 'Primo avvio e collegamento Home Assistant', ui.FIRST_BOOT_GUIDE)
    host = config['hostname'] + '.local'
    key = session / 'installer-key'
    command = ['ssh', '-i', key, '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=5',
               '-o', 'StrictHostKeyChecking=accept-new', '-o', 'IdentitiesOnly=yes',
               '-o', 'UserKnownHostsFile=' + json.dumps(str(session / 'known_hosts')), 'root@' + host]
    print('Attendo l’avvio del nuovo Lenovo e verifico i servizi (fino a tre minuti)…', flush=True)
    check = ('test "$(uname -r)" = 7.1.3-msm8953 && '
             'systemctl is-active home-companion home-companion-brain thinksmart-motion thinksmart-vision thinksmart-proxy && '
             'test -e /dev/dri/card0 && test -d /sys/class/backlight/backlight && '
             'aplay -l | grep -q cd-18781y')
    for _ in range(30):
        result = subprocess.run([str(a) for a in command] + [check],
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=15)
        if result.returncode == 0:
            write_json(session / 'progress.json', {'phase': 'boot-verified', 'serial': config['serial']})
            print('Servizi principali e hardware di base verificati.\n'
                  'Sul Lenovo apri Home Assistant e completa il collegamento tramite QR.\n'
                  'Il programma non ha riprodotto suoni né avviato musica.')
            return True
        time.sleep(3)
    print('Flash completato e verificato. Avvio non confermato via rete.\n'
          'Non viene eseguito un altro flash: controlla lo schermo e la rete Wi-Fi.\n'
          'Il backup Android è disponibile nel menu Ripristina.')
    return False


def install(private):
    from thinksmart.edl import Edl
    from thinksmart.image import build
    adb_serial, profile = guided_android()
    print('Compatibile con il profilo disponibile: ' + profile)
    config = settings(adb_serial)
    check_network(config)
    # A distinct directory prevents silent reuse of backups or host identities across devices.
    session = private / ('session-' + datetime.datetime.now().strftime('%Y%m%d-%H%M%S'))
    session.mkdir(mode=0o700)
    write_json(session / 'android-proof.json', {'serial': adb_serial, 'profile': profile})
    command = edl_command(private)
    enter_edl(adb_serial)
    edl = Edl(command, session)
    serial = edl.identify()
    require(serial == adb_serial, 'Il dispositivo in EDL è diverso dal Lenovo verificato in Android')
    table = edl.table()
    validate_stock(table, ROOT / 'thinksmart/stock-gpt.layout')
    config['serial'] = serial
    free = shutil.disk_usage(private).free
    # Full backup + system + independent read-back + chroot/download headroom.
    needed = DISK_BYTES + transformed(table).by_name('system').size * SECTOR * 2 + 6 * 1024**3
    require(free >= needed, f'Servono circa {needed / 1024**3:.1f} GiB liberi per questa conversione; '
            f'disponibili {free / 1024**3:.1f} GiB')
    write_json(session / 'settings.json', config)
    ui.stage(4, 'Backup Android completo', ui.BACKUP_GUIDE)
    print('Creo e controllo il backup completo di Android. Nessuna scrittura sul Lenovo…', flush=True)
    edl.backup(table)
    ui.stage(5, 'Preparazione di Debian e Deskview', ui.IMAGE_GUIDE)
    print('Backup completo verificato. Preparo il sistema mentre il Lenovo resta in attesa.', flush=True)
    image = build(session, config, transformed(table).by_name('system').size)
    verify_payload()
    flash(edl, table, image, session)
    first_boot(session, config)
    print('Backup e chiave di manutenzione conservati in: ' + str(session))


def restore(private):
    from thinksmart.edl import Edl
    sessions = sorted(p.parent for p in private.glob('session-*/backup.json'))
    require(sessions, 'Nessun backup Android creato da questo installer')
    for i, path in enumerate(sessions, 1):
        print(f'{i}. {path.name}')
    value = ask('Backup da ripristinare')
    require(value.isdecimal() and 1 <= int(value) <= len(sessions), 'Scelta non valida')
    session = sessions[int(value) - 1]
    enter_edl()
    edl = Edl(edl_command(private), session)
    edl.identify()
    backup = edl.validate_backup()
    print('Ripristino integrale di Android: verranno sostituiti TUTTI i dati attuali del Lenovo.\n'
          'Comando previsto: edl ws 0 <backup completo di questo Lenovo>, seguito da rilettura integrale.')
    phrase = ui.confirmation_word('restore') + ' ' + edl.serial
    require(input('Digita ' + phrase + ': ').strip() == phrase, 'Ripristino non autorizzato')
    edl.windows = [(0, TOTAL)]
    edl.authorized = True
    edl.write_verified(0, backup, 'Android originale completo')
    edl.call(['reset', '--resetmode=reset'])
    edl.authorized = False
    write_json(session / 'progress.json', {'phase': 'android-restored', 'serial': edl.serial})
    print('Android ripristinato e riletto integralmente. Backup conservato sul PC.')


def demo():
    print('DIMOSTRAZIONE — nessun accesso a USB, rete, sudo o configurazioni personali.')
    for number, title, guide in (
        (1, 'Collegamento Android e autorizzazione USB', ui.ANDROID_GUIDE),
        (2, 'Configurazione del nuovo dispositivo', ui.CONFIG_GUIDE),
        (3, 'Modalità USB di installazione (EDL)', ui.EDL_GUIDE),
        (4, 'Backup Android completo', ui.BACKUP_GUIDE),
        (5, 'Preparazione di Debian e Deskview', ui.IMAGE_GUIDE),
        (6, 'Riepilogo e conferma', ui.CONFIRM_GUIDE),
        (7, 'Installazione e verifica delle scritture', ui.FLASH_GUIDE),
        (8, 'Primo avvio e collegamento Home Assistant', ui.FIRST_BOOT_GUIDE),
    ):
        ui.stage(number, title, guide)
    print('Esempio soltanto: nessun dispositivo viene letto o modificato.')


def main():
    language_parser = argparse.ArgumentParser(add_help=False)
    language_parser.add_argument('--lang', choices=tuple(ui.LANGUAGE_PROFILES))
    initial, _ = language_parser.parse_known_args()
    if initial.lang:
        ui.set_language(initial.lang)
    parser = argparse.ArgumentParser(description=ui.tr('Deskview Installer — da Android a Deskview'))
    parser.add_argument('--lang', choices=tuple(ui.LANGUAGE_PROFILES), help='Lingua installer / Installer language')
    parser.add_argument('--action', choices=('1', '2', '3'), help=argparse.SUPPRESS)
    parser.add_argument('--demo', action='store_true', help=ui.tr('dimostrazione senza hardware o modifiche'))
    parser.add_argument('--check-bundle', action='store_true', help=ui.tr('verifica tutti i checksum locali'))
    parser.add_argument('--audit-backup', type=Path, help=ui.tr('analisi offline di un backup Android esistente'))
    parser.add_argument('--private-dir', type=Path, default=ROOT / 'private', help=ui.tr('cartella privata di lavoro e backup'))
    args = parser.parse_args()
    ui.choose_language(args.lang)
    print(f'Deskview Installer {__version__}\n')
    if args.demo:
        demo()
        return
    if args.audit_backup:
        require(args.audit_backup.stat().st_size == DISK_BYTES, 'Backup incompleto')
        table = from_disk(args.audit_backup)
        validate_stock(table, ROOT / 'thinksmart/stock-gpt.layout')
        new = transformed(table)
        parse(*encode(new))
        print(f'Backup integro nella struttura: {len(table.entries)} partizioni Android; '
              f'nuovo sistema {new.by_name("system").size} settori.\n'
              'Questa analisi offline non certifica la variante hardware e non esegue scritture.')
        return
    if args.check_bundle:
        manifest = verify_payload()
        print(f'Pacchetto verificato: {len(manifest["files"])} file, versione {manifest["version"]}.')
        return
    host_check()
    print('1. Verifica compatibilità Android (sola lettura)\n'
          '2. Converti Android nel nostro ambiente completo\n'
          '3. Ripristina Android da un backup di questo programma\n'
          '4. Esci')
    selection = args.action or ask('Scegli', '1')
    if selection == '4':
        return
    require(selection in ('1', '2', '3'), 'Scelta non valida')
    root_needed(selection)
    os.umask(0o077)
    private = args.private_dir.resolve()
    private.mkdir(mode=0o700, parents=True, exist_ok=True)
    private.chmod(0o700)
    with (private / 'installer.lock').open('a') as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ValueError('Un’altra installazione è già in corso') from None
        if selection != '1':
            if (ROOT / 'seed.json').is_file() and not (ROOT / 'payload/manifest.json').is_file():
                from thinksmart.public_inputs import prepare_public
                print('Preparo i file della scheda sul PC prima di accedere alla memoria del Lenovo.')
                prepare_public(ROOT, (ROOT / 'payload').resolve(), progress=print)
            else:
                verify_payload()
        dependencies(check_only=selection == '1')
        if selection == '1':
            _, profile = guided_android()
            print('Compatibile: ' + profile + '. Nessuna modifica al Lenovo.')
        else:
            with usb_transport():
                if selection == '2':
                    install(private)
                else:
                    restore(private)


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        print('\nProcedura interrotta. I backup restano sul PC; se il flash era iniziato usa Ripristina Android.', file=sys.stderr)
        raise SystemExit(130)
    except (ValueError, OSError, subprocess.SubprocessError, KeyError) as error:
        # Subprocess errors can embed sensitive paths or remote text: print only their class.
        message = str(error) if isinstance(error, ValueError) else type(error).__name__
        print('\nSTOP: ' + message, file=sys.stderr)
        raise SystemExit(1)
