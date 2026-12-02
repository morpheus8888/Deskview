#!/usr/bin/env python3
"""Local person/cat gate. Unix socket, transient JPEGs, no network/cloud/storage."""
import argparse
import json
import os
import socket
import struct
import time
from pathlib import Path

MAX_IMAGE = 2 * 1024 * 1024


def accepted(class_id, confidence):
    # Low threshold preserves truncated people/cats at the camera boundary;
    # spatial + temporal motion confirmation is still required upstream.
    return class_id in (8, 15) and confidence >= 0.25


def read_exact(connection, size):
    data = bytearray()
    while len(data) < size:
        chunk = connection.recv(size - len(data))
        if not chunk:
            raise EOFError("truncated request")
        data.extend(chunk)
    return bytes(data)


class Detector:
    def __init__(self, model_dir, rotation=180):
        import cv2
        import numpy
        self.cv2, self.numpy = cv2, numpy
        self.rotation = rotation
        cv2.setNumThreads(2)
        self.net = cv2.dnn.readNetFromCaffe(
            str(Path(model_dir) / "deploy.prototxt"),
            str(Path(model_dir) / "mobilenet.caffemodel"),
        )

    def detect(self, jpeg):
        cv2, np = self.cv2, self.numpy
        image = cv2.imdecode(np.frombuffer(jpeg, dtype=np.uint8), cv2.IMREAD_COLOR)
        if image is None:
            raise ValueError("invalid JPEG")
        # Native ThinkSmart JPEG output is upside down.
        if self.rotation == 180:
            image = cv2.rotate(image, cv2.ROTATE_180)
        # A second view removes much of the ceiling, improving truncated
        # subjects near the lower/side boundary without changing the camera.
        for view in (image, image[int(image.shape[0] * .40):, :]):
            blob = cv2.dnn.blobFromImage(view, 0.007843, (300, 300), 127.5, False)
            self.net.setInput(blob)
            detections = self.net.forward().reshape(-1, 7)
            valid = [row for row in detections if accepted(int(row[1]), float(row[2]))]
            if valid:
                best = max(valid, key=lambda row: row[2])
                return ("P" if int(best[1]) == 15 else "C"), float(best[2])
        return "N", 0.0



def serve(detector, path):
    path = Path(path)
    path.unlink(missing_ok=True)
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as server:
        server.bind(str(path))
        path.chmod(0o600)
        server.listen(2)
        print("person/cat guard ready", flush=True)
        while True:
            connection, _ = server.accept()
            with connection:
                connection.settimeout(3)
                try:
                    size = struct.unpack("!I", read_exact(connection, 4))[0]
                    if not 0 < size <= MAX_IMAGE:
                        raise ValueError("invalid size")
                    image = read_exact(connection, size)
                    started = time.monotonic()
                    kind, confidence = detector.detect(image)
                    connection.sendall(f"{kind} {confidence:.4f}\n".encode())
                    print(f"guard {kind} score={confidence:.4f} ms={(time.monotonic()-started)*1000:.0f}", flush=True)
                except (ValueError, EOFError, OSError) as error:
                    print(f"guard request failed: {type(error).__name__}", flush=True)
                    try:
                        connection.sendall(b"E 0\n")
                    except OSError:
                        pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--models", required=True)
    parser.add_argument("--rotation", type=int, choices=(0, 180), default=180)
    parser.add_argument("--socket")
    parser.add_argument("--image")
    args = parser.parse_args()
    detector = Detector(args.models, args.rotation)
    if args.image:
        started = time.monotonic()
        kind, score = detector.detect(Path(args.image).read_bytes())
        print(json.dumps({"kind": kind, "score": score, "seconds": time.monotonic()-started}))
    elif args.socket:
        serve(detector, args.socket)
    else:
        parser.error("--socket or --image is required")


if __name__ == "__main__":
    main()
