"""Offline PP-OCRv5 recognizer for benchmark-only grayscale line crops."""
import hashlib
import json
import math
from pathlib import Path
import struct
import sys
import time

import numpy as np
import onnxruntime as ort
from PIL import Image

MODEL_SHA256 = "b20bd37c168a570f583afbc8cd7925603890efbcdc000a59e22c269d160b5f5a"
MAX_PIXELS = 512 * 1024
MAX_WIDTH = 2048
HEIGHT = 48
BASE_WIDTH = 320


def tensor(pixels, width, height):
    target = math.ceil(HEIGHT * width / height)
    if not 1 <= target <= MAX_WIDTH:
        raise ValueError("unqualified crop aspect ratio")
    # Keep aspect ratio, normalize pixel values to [-1, 1], then zero pad.
    # All three channels are identical because the other engines see grey.
    image = Image.frombytes("L", (width, height), pixels)
    image = image.resize((target, HEIGHT), Image.Resampling.BILINEAR)
    result = np.zeros((1, 3, HEIGHT, max(BASE_WIDTH, target)), dtype=np.float32)
    result[0, :, :, :target] = np.asarray(image, dtype=np.float32) / 127.5 - 1
    return result


def decode(sequence, alphabet):
    chars = []
    previous = None
    for symbol in sequence:
        if symbol != previous and symbol != 0:
            chars.append(alphabet[symbol - 1])
        previous = symbol
    return "".join(chars)


def exact_read(stream, count):
    data = stream.read(count)
    if len(data) != count:
        raise ValueError("truncated crop message")
    return data


def write_json(obj):
    print(json.dumps(obj, ensure_ascii=True, separators=(",", ":")), flush=True)


def main():
    if len(sys.argv) != 2:
        raise ValueError("specify one local ONNX model")
    start = time.perf_counter()
    with Path(sys.argv[1]).open("rb") as model:
        data = model.read(12 * 1024 * 1024 + 1)
    if hashlib.sha256(data).hexdigest() != MODEL_SHA256:
        raise ValueError("Latin model SHA-256 mismatch")
    options = ort.SessionOptions()
    options.intra_op_num_threads = 1
    options.inter_op_num_threads = 1
    options.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
    session = ort.InferenceSession(data, sess_options=options, providers=["CPUExecutionProvider"])
    alphabet = session.get_modelmeta().custom_metadata_map["character"].splitlines() + [" "]
    if session.get_providers() != ["CPUExecutionProvider"] or len(alphabet) + 1 != 504:
        raise ValueError("unexpected Latin model contract")
    name = session.get_inputs()[0].name
    write_json({"runtime": ort.__version__, "load_ms": (time.perf_counter() - start) * 1000})
    stream = sys.stdin.buffer
    while True:
        header = stream.read(8)
        if not header:
            return
        if len(header) != 8:
            raise ValueError("truncated crop header")
        width, height = struct.unpack("<II", header)
        if not 1 <= width * height <= MAX_PIXELS:
            raise ValueError("crop size out of bounds")
        pixels = exact_read(stream, width * height)
        start = time.perf_counter()
        values = session.run(None, {name: tensor(pixels, width, height)})[0]
        if values.ndim != 3 or values.shape[0] != 1 or values.shape[2] != len(alphabet) + 1:
            raise ValueError("unexpected CTC output")
        text = decode(values[0].argmax(axis=-1), alphabet)
        write_json({"text": text, "compute_ms": (time.perf_counter() - start) * 1000})


if __name__ == "__main__":
    main()
