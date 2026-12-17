import struct

ALIGN = 32
SPECIALS = ["<|im_start|>", "<|im_end|>", "<|endoftext|>"]
VOCAB = 256 + len(SPECIALS)
HIDDEN = 256
HEADS = 2
HEADS_KV = 1
HEAD_DIM = HIDDEN // HEADS
KV_DIM = HEADS_KV * HEAD_DIM
FEED_FORWARD = 512
LAYERS = 2


def text(value: str) -> bytes:
    raw = value.encode("utf-8")
    return struct.pack("<Q", len(raw)) + raw


def meta_str(key: str, value: str) -> bytes:
    return text(key) + struct.pack("<I", 8) + text(value)


def meta_u32(key: str, value: int) -> bytes:
    return text(key) + struct.pack("<I", 4) + struct.pack("<I", value)


def meta_f32(key: str, value: float) -> bytes:
    return text(key) + struct.pack("<I", 6) + struct.pack("<f", value)


def meta_strings(key: str, items) -> bytes:
    body = b"".join(text(item) for item in items)
    return text(key) + struct.pack("<IIQ", 9, 8, len(items)) + body


def meta_i32(key: str, items) -> bytes:
    body = struct.pack("<%di" % len(items), *items)
    return text(key) + struct.pack("<IIQ", 9, 5, len(items)) + body


def bytes_to_unicode():
    keep = list(range(33, 127)) + list(range(161, 173)) + list(range(174, 256))
    codes = list(keep)
    extra = 0
    for byte in range(256):
        if byte not in keep:
            keep.append(byte)
            codes.append(256 + extra)
            extra += 1
    return [chr(code) for code in codes]


def build() -> bytes:
    tokens = bytes_to_unicode() + SPECIALS
    types = [1] * 256 + [3] * len(SPECIALS)

    specs = [
        ("token_embd.weight", [HIDDEN, VOCAB], 0.01),
        ("output_norm.weight", [HIDDEN], 1.0),
    ]
    for index in range(LAYERS):
        specs.extend([
            (f"blk.{index}.attn_norm.weight", [HIDDEN], 1.0),
            (f"blk.{index}.ffn_norm.weight", [HIDDEN], 1.0),
            (f"blk.{index}.attn_q.weight", [HIDDEN, HIDDEN], 0.01),
            (f"blk.{index}.attn_q.bias", [HIDDEN], 0.0),
            (f"blk.{index}.attn_k.weight", [HIDDEN, KV_DIM], 0.01),
            (f"blk.{index}.attn_k.bias", [KV_DIM], 0.0),
            (f"blk.{index}.attn_v.weight", [HIDDEN, KV_DIM], 0.01),
            (f"blk.{index}.attn_v.bias", [KV_DIM], 0.0),
            (f"blk.{index}.attn_output.weight", [HIDDEN, HIDDEN], 0.01),
            (f"blk.{index}.ffn_gate.weight", [HIDDEN, FEED_FORWARD], 0.01),
            (f"blk.{index}.ffn_up.weight", [HIDDEN, FEED_FORWARD], 0.01),
            (f"blk.{index}.ffn_down.weight", [FEED_FORWARD, HIDDEN], 0.01),
        ])

    data = bytearray()
    infos = []
    for name, dims, value in specs:
        while len(data) % ALIGN:
            data.append(0)
        count = 1
        for dim in dims:
            count *= dim
        offset = len(data)
        data.extend(struct.pack("<%df" % count, *([value] * count)))
        infos.append((name, dims, offset))

    metas = b"".join([
        meta_str("general.architecture", "qwen2"),
        meta_u32("qwen2.block_count", LAYERS),
        meta_u32("qwen2.embedding_length", HIDDEN),
        meta_u32("qwen2.feed_forward_length", FEED_FORWARD),
        meta_u32("qwen2.attention.head_count", HEADS),
        meta_u32("qwen2.attention.head_count_kv", HEADS_KV),
        meta_u32("qwen2.context_length", 128),
        meta_f32("qwen2.attention.layer_norm_rms_epsilon", 1e-6),
        meta_f32("qwen2.rope.freq_base", 10000.0),
        meta_str("tokenizer.ggml.model", "gpt2"),
        meta_str("tokenizer.ggml.pre", "qwen2"),
        meta_strings("tokenizer.ggml.tokens", tokens),
        meta_i32("tokenizer.ggml.token_type", types),
        meta_strings("tokenizer.ggml.merges", []),
    ])

    header = b"GGUF" + struct.pack("<IQQ", 3, len(infos), 14)
    body = bytearray(header + metas)
    for name, dims, offset in infos:
        body.extend(text(name))
        body.extend(struct.pack("<I", len(dims)))
        for dim in dims:
            body.extend(struct.pack("<Q", dim))
        body.extend(struct.pack("<I", 0))
        body.extend(struct.pack("<Q", offset))
    while len(body) % ALIGN:
        body.append(0)
    body.extend(data)
    return bytes(body)
