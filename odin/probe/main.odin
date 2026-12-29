package main
import "core:fmt"
import s "sherpa/sherpa"
main :: proc() {
    fmt.println(s.SherpaOnnxGetVersionStr())
    P :: "models/kokoro-int8-en-v0_19/"
    c := s.SherpaOnnxOfflineTtsConfig{
        model = {num_threads = 2, provider = "cpu", kokoro = {
            model = P+"model.int8.onnx", voices = P+"voices.bin", tokens = P+"tokens.txt",
            data_dir = P+"espeak-ng-data", length_scale = 1,
        }},
        max_num_sentences = 1, silence_scale = 1,
    }
    t := s.SherpaOnnxCreateOfflineTts(&c)
    assert(t != nil)
    defer s.SherpaOnnxDestroyOfflineTts(t)
    a := s.SherpaOnnxOfflineTtsGenerate(t,"Ready, choom.",0,1.0)
    assert(a != nil && a.n > 0 && a.samples != nil)
    defer s.SherpaOnnxDestroyOfflineTtsGeneratedAudio(a)
    peak: f32
    for v in ([^]f32)(a.samples)[:a.n] { peak = max(peak, abs(v)) }
    assert(peak > 0)
    fmt.println(a.n, a.sample_rate, peak)
}
