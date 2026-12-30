"""One private CPU model per child. stdin EOF terminates the child."""
import json
import os
import sys
from pathlib import Path


def send(kind, value):
    print(json.dumps({kind: value}, ensure_ascii=True), flush=True)


def opus(root):
    import ctranslate2
    import sentencepiece as sp

    path = root / "opus-ru-en"
    source = sp.SentencePieceProcessor(model_proto=(path / "source.spm").read_bytes())
    target = sp.SentencePieceProcessor(model_proto=(path / "target.spm").read_bytes())
    engine = ctranslate2.Translator(str(path), device="cpu", compute_type="int8",
                                  inter_threads=1, intra_threads=4)

    def translate(text):
        tokens = source.encode(text, out_type=str) + ["</s>"]
        if len(tokens) > 512:
            raise ValueError("Разделите реплику на части")
        result = engine.translate_batch([tokens], beam_size=4, max_decoding_length=256,
                                        max_input_length=0)[0].hypotheses[0]
        if len(result) >= 256:
            raise ValueError("Слишком длинный перевод")
        return target.decode(result).strip()
    return translate


def giga(root):
    import numpy as np
    import onnxruntime as ort
    ort.disable_telemetry_events()
    import onnx_asr

    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 4
    opts.inter_op_num_threads = 1
    engine = onnx_asr.load_model("gigaam-v4-e2e-rnnt", path=str(root / "gigaam-v4"),
                                 quantization="int8", sess_options=opts,
                                 providers=["CPUExecutionProvider"])

    def recognize(header):
        rate, count = header
        if not (8000 <= rate <= 192000 and 0 < count <= rate * 31):
            raise ValueError("Неверная длина записи")
        data = sys.stdin.buffer.read(count * 4)
        if len(data) != count * 4:
            raise EOFError("Запись прервана")
        return engine.recognize(np.frombuffer(data, dtype="<f4"), sample_rate=rate).strip()
    return recognize


def piper(root):
    import base64
    import onnxruntime as ort
    ort.disable_telemetry_events()
    from piper_tts import PiperVoice, SynthesisConfig
    from piper_tts.config import PiperConfig

    path = root / "piper-vctk" / "en_GB-vctk-medium.onnx"
    config = PiperConfig.from_dict(json.loads(Path(str(path) + ".json").read_bytes()))
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = int(sys.argv[2])
    opts.inter_op_num_threads = 1
    synth = PiperVoice(ort.InferenceSession(str(path), opts, providers=["CPUExecutionProvider"]), config)

    def speak(request):
        text, index, speed = request
        options = SynthesisConfig(speaker_id=index, length_scale=config.length_scale / speed)
        for part in synth.synthesize(text, options):
            if part.sample_rate != 22050:
                raise ValueError("Unexpected Piper sample rate")
            pcm = part.audio_int16_bytes
            for i in range(0, len(pcm), 32768):
                send("Delta", base64.b64encode(pcm[i:i+32768]).decode("ascii"))
        return ""
    return speak


def main(role):
    if role == "check":
        import onnxruntime
        onnxruntime.disable_telemetry_events()
        import ctranslate2, sentencepiece, onnx_asr, numpy
        return
    infer = {"opus": opus, "giga": giga, "piper": piper}[role](Path.cwd() / "models")
    send("Ready", [1, dict(device="CPU", layers=0, estimate=0, reason="")])
    for line in sys.stdin.buffer:
        result = infer(json.loads(line))
        if role == "opus":
            send("Delta", result)
        send("Text", result)


if __name__ == "__main__":
    # Keep native library diagnostics out of the protocol stream.
    sys.stdout = os.fdopen(os.dup(1), "w", encoding="utf-8")
    os.dup2(2, 1)
    try:
        main(sys.argv[1])
    except Exception as exc:
        send("Failure", f"{sys.argv[1]} · {str(exc)[:300]}")
        sys.exit(1)
