# SPDX-License-Identifier: GPL-3.0-or-later
from pathlib import Path
import gzip
import io
import subprocess
import tarfile
import tempfile
import unittest

from thinksmart.bundle import BOOT_FILES, boot_contents, compact_boot, compress_archive, optimize_parts


def boot(path, missing=None, duplicate=False):
    with tarfile.open(path, 'w') as archive:
        for name in sorted(BOOT_FILES | {'dtbs/qcom/unrelated-board.dtb'}):
            if name == missing:
                continue
            data = ('input:' + name).encode()
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = 0o755 if name == 'vmlinuz' else 0o644
            archive.addfile(info, io.BytesIO(data))
            if duplicate and name == 'vmlinuz':
                archive.addfile(info, io.BytesIO(data))


class BundleTests(unittest.TestCase):
    def test_only_unused_boards_removed_required_files_and_modes_preserved(self):
        with tempfile.TemporaryDirectory() as tmp:
            source, target = Path(tmp) / 'boot.tar', Path(tmp) / 'boot.tar.gz'
            boot(source)
            compact_boot(source, target)
            self.assertEqual(boot_contents(source), boot_contents(target))
            with tarfile.open(target) as archive:
                self.assertEqual(set(archive.getnames()), BOOT_FILES)
                self.assertEqual(archive.getmember('vmlinuz').mode, 0o755)
            extracted = Path(tmp) / 'extracted'
            extracted.mkdir()
            subprocess.run(['tar', '-xf', str(target), '-C', str(extracted)], check=True)
            self.assertTrue((extracted / 'dtbs/qcom/apq8053-lenovo-cd-18781y.dtb').is_file())

    def test_missing_or_duplicate_kernel_refused_before_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            source, target = Path(tmp) / 'boot.tar', Path(tmp) / 'boot.tar.gz'
            for options in ({'missing': 'initramfs'}, {'duplicate': True}):
                boot(source, **options)
                with self.assertRaises(ValueError):
                    compact_boot(source, target)
                self.assertFalse(target.exists())

    def test_modules_archive_compression_is_lossless_and_deterministic(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / 'modules.tar'
            source.write_bytes(bytes(range(256)) * 1024)
            a, b = Path(tmp) / 'a.gz', Path(tmp) / 'b.gz'
            compress_archive(source, a)
            compress_archive(source, b)
            self.assertEqual(gzip.decompress(a.read_bytes()), source.read_bytes())
            self.assertEqual(a.read_bytes(), b.read_bytes())

    def test_optimization_is_idempotent_and_retains_all_non_boot_contents(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            parts = root / 'parts'
            parts.mkdir()
            boot(parts / 'boot.tar')
            for name in ('modules-7.1.3-msm8953', 'firmware', 'ucm'):
                (parts / (name + '.tar')).write_bytes((name * 200).encode())
            changes = optimize_parts(root)
            self.assertEqual(len(changes), 4)
            self.assertEqual(optimize_parts(root), [])
            self.assertFalse(list(parts.glob('*.tar')))
            for name in ('modules-7.1.3-msm8953', 'firmware', 'ucm'):
                self.assertEqual(gzip.decompress((parts / (name + '.tar.gz')).read_bytes()), (name * 200).encode())

    def test_ambiguous_raw_and_compressed_inputs_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = Path(tmp) / 'parts'
            parts.mkdir()
            boot(parts / 'boot.tar')
            (parts / 'boot.tar.gz').write_bytes(b'existing')
            with self.assertRaises(ValueError):
                optimize_parts(Path(tmp))
            self.assertTrue((parts / 'boot.tar').exists())


if __name__ == '__main__':
    unittest.main()
