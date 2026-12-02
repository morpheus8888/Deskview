"""Offline C client transport, response validation, cache and unavailable guard."""
import socket
import struct
import subprocess
import tempfile
import threading
from pathlib import Path

def main():
    for reply, expected, status in [(b'P .8\n', 1, 'P'), (b'C .3863\n', 1, 'C'),
        (b'N 0\n', 0, 'N'), (b'E 0\n', 0, 'E'), (b'P nan\n', 0, 'E'),
        (b'P .1\n', 0, 'E'), (b'P .9', 0, 'E')]:
        with tempfile.TemporaryDirectory() as folder:
            path = str(Path(folder) / 's')
            with socket.socket(socket.AF_UNIX) as server:
                server.bind(path); server.listen(1)
                errors=[]
                def respond():
                    try:
                        with server.accept()[0] as connection:
                            data=connection.recv(4)
                            assert struct.unpack('!I',data)[0]==2
                            assert connection.recv(2)==b'\xff\xd8'
                            connection.sendall(reply)
                    except Exception as e:
                        errors.append(e)
                thread=threading.Thread(target=respond);thread.start()
                result=subprocess.run(['/tmp/thinksmart-guard-client-test',path,str(expected)],text=True,capture_output=True,check=True)
                thread.join(3);assert not thread.is_alive() and not errors
                assert result.stdout.startswith(status+' '),result.stdout
    result=subprocess.run(['/tmp/thinksmart-guard-client-test','/tmp/missing-thinksmart-test.sock','0'],text=True,capture_output=True,check=True)
    assert result.stdout.startswith('E ')
    result=subprocess.run(['/tmp/thinksmart-guard-client-test','unset','0'],text=True,capture_output=True,check=True)
    assert result.stdout.startswith('E ')
    print('PASS: C transport person/cat/empty, malformed/low/partial replies, cached result and missing guard')

if __name__=='__main__':
    main()
