import os
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest

USER = Path(__file__).resolve().parents[1]
SOURCE = USER / "src"
OLD = b"previous output\n" * 100


class OutputTests(unittest.TestCase):
	@classmethod
	def setUpClass(cls):
		tmp = tempfile.TemporaryDirectory()
		cls.addClassCleanup(tmp.cleanup)
		cls.root = Path(tmp.name)
		cls.binary = cls.root / "fixture"
		cc = [os.getenv("CC", "cc"), "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-pthread",
			"-I", USER / "include", "-I", SOURCE]
		for unit in ("io", "output"):
			subprocess.run([*cc, "-include", USER / "tests" / "io_faults.h", "-c",
				SOURCE / (unit + ".c"), "-o", cls.root / (unit + ".o")], check=True)
		units = ["options", "session", "writer", "trailer", "report"]
		subprocess.run([*cc, *(SOURCE / (u + ".c") for u in units), USER / "tests" / "fixture.c",
			cls.root / "io.o", cls.root / "output.o", "-o", cls.binary], check=True)

	def check_case(self, mode, code, *args, name="sample"):
		with tempfile.TemporaryDirectory(dir=self.root) as work:
			path = Path(work) / "sample.ktr"
			path.write_bytes(OLD)
			result = subprocess.run([self.binary, "trace", "--uid", "1", name, "--out", path, *args],
				capture_output=True, text=True, env=dict(os.environ, SCENARIO=mode), timeout=5)
			self.assertEqual(result.returncode, code, (mode, result.stdout, result.stderr))
			parts = list(path.parent.glob("sample.ktr.partial.*"))
			if code:
				self.assertEqual(path.read_bytes(), OLD)
				self.assertNotIn("stopped:", result.stdout)
				self.assertEqual(len(parts), int(code == 1 and mode not in ("busy", "start", "empty")))
				return result.stdout, parts[0].read_bytes() if parts else None
			self.assertEqual(parts, [])
			self.assertIn("stopped:", result.stdout)
			return result.stdout + result.stderr, path.read_bytes()

	def records(self, data, tlvs=1):
		self.assertEqual(struct.unpack_from("<II", data), (0x4652544b, 2))
		offset, size, count, _, magic, version = struct.unpack_from("<QQIIII", data, len(data) - 32)
		self.assertEqual((offset + size, count, magic, version), (len(data), tlvs, 0x5452544b, 1))
		self.assertEqual(struct.unpack_from("<II", data, offset), (1, 104))
		meta = struct.unpack_from("<5Q2I6Q2I", data, offset + 8)
		self.assertEqual(meta[9], offset - 416)
		return data[416:offset], meta

	def test_success_and_short_writes(self):
		for case in ("ok", "short", "legacy"):
			log, data = self.check_case(case, 0, "--buf-mb", "8")
			self.assertIn("buf=8MB", log)
			records, meta = self.records(data)
			self.assertEqual(records, struct.pack("<QQQIIHHI", 1, 4096, 0, 7, 0xd503201f, 0, 0, 1))
			self.assertEqual(meta[1], 1)
			self.assertEqual(meta[-1], 1 if case == "legacy" else 3)

	def test_snapshot_maps_and_symbols(self):
		log, data = self.check_case("metadata", 0)
		rows, meta = self.records(data, 3)
		self.assertEqual((meta[1], meta[8], meta[9]), (1, 88, 88))
		self.assertEqual(rows[40:], struct.pack("<QQQIIHHIQ", 1, 0x3450, 1, 7, 8, 0, 64, 1, 0x1020304050607080))
		maps = b"00001000-00002000 r-xp 00000000 00:00 0 /sample.so\n"
		symbol = struct.pack("<IIQqII64sIIII5s", 0x4d59534b, 1, 0, 0, 1, 5, b"sample.so", 0, 4, 0, 0, b"demo")
		self.assertEqual(data[416 + len(rows) + 112:-32],
			struct.pack("<II", 2, len(maps)) + maps + struct.pack("<II", 3, len(symbol)) + symbol)
		self.assertIn("syms=1(117B)", log)

	def test_final_queue(self):
		log, data = self.check_case("backlog", 0)
		rows, meta = self.records(data)
		self.assertIn("stop=signal", log)
		self.assertEqual(meta[1], 67)
		self.assertEqual([struct.unpack_from("<Q", rows, i)[0] for i in range(0, len(rows), 40)], list(range(1, 68)))

	def test_writer_buffer_reuse(self):
		log, data = self.check_case("chunks", 0, "--buf-mb", "8")
		self.assertIn("alloc_buf=8MB", log)
		rows, meta = self.records(data)
		self.assertEqual((meta[1], len(rows)), (6 * 32768, 9 * 1024 * 1024))
		for n in range(1, 7):
			record = struct.pack("<QQQIIHHIQ", n, 4096, 1, 7, 0xd503201f, 0, 0, 1, 0x1020304050607080 + n)
			batch = record * 32768
			self.assertEqual(rows[(n - 1) * len(batch):n * len(batch)], batch)

	def test_optional_symbols(self):
		log, data = self.check_case("sym-error", 0)
		self.assertIn("symbols unavailable for sample.so", log)
		self.assertEqual(len(self.records(data, 2)[0]), 40)
		log, data = self.check_case("metadata", 0, "--no-syms")
		self.assertNotIn("symbols unavailable", log)
		self.assertEqual(len(self.records(data, 2)[0]), 88)

	def test_old_output_survives(self):
		for case in ("busy", "start", "stop", "disk", "footer", "version", "sync", "close", "rename", "empty",
				"slots", "error", "mismatch", "loop", "mid-write", "mid-version"):
			with self.subTest(case=case):
				log, data = self.check_case(case, 1)
				if case == "disk":
					self.assertIn("bytes=0 ", log)
				if case == "mid-write":
					self.assertIn("bytes=13 ", log)
					self.assertEqual(data[416:], struct.pack("<QQ", 1, 4096)[:13])
				if case in ("footer", "version", "mid-version"):
					self.assertEqual(len(data), 456)
					self.assertEqual(struct.unpack_from("<II", data), (0x4652544b, 1))
				if case == "loop":
					self.assertIn("reason=loop-limit", log)
				if case in ("sync", "close", "rename"):
					self.assertEqual(len(self.records(data)[0]), 40)

	def test_partial_data_and_missing_metadata(self):
		for case in ("partial", "status", "drops"):
			log, data = self.check_case(case, 1)
			rows, meta = self.records(data)
			self.assertEqual(len(rows), 40)
			self.assertTrue(meta[-1] & 16)
			if case == "status":
				self.assertIn("steps=unknown dropped=unknown", log)
				self.assertEqual(meta[-1] & 1, 0)
			if case == "drops":
				self.assertEqual((meta[2], meta[7]), (3, 2))
				self.assertIn("dropped=3(insn=1 snap=2)", log)

	def test_invalid_options(self):
		for name in ("", "/folder/", "--out", "x" * 64):
			with self.subTest(name=name):
				self.check_case("invalid", 2, name=name)
		for args in (("--duration", "1s"), ("--loop-limit", "-1"), ("--max-steps", "18446744073709551616"),
				("--entry", "10000000000000000"), ("--range", "1-3"), ("--entry-va", "1"),
				("--buf-mb", "7"), ("--launch",), ("--no-snap", "--snap-raw"), ("--no-follow",)):
			with self.subTest(args=args):
				self.check_case("invalid", 2, *args)


if __name__ == "__main__":
	unittest.main()
