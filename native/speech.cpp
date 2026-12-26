// Speech to words, on whisper.cpp. Built twice (scripts/build-speech.sh): for any 64-bit PC and for AVX2.
#include <algorithm>
#include <cstdint>
#include <cstring>
#include "whisper.h"

#ifndef ZR_SPEECH
#define ZR_SPEECH zr_speech_base
#endif

struct Job {
    void *ud;
    int (*progress)(void *, int);
};
static void quiet(ggml_log_level, const char *, void *) {}

// `pcm` is 16 kHz mono. `lang` is a two-letter code or "auto". Times are in hundredths of a second.
// Returns 0, 1 when stopped, or -1 for a bad model, -2 when recognition failed.
extern "C" int ZR_SPEECH(const void *model, size_t size, const float *pcm, int n, const char *lang, int translate,
                         const char *prompt, int threads, void *ud,
                         void (*token)(void *, const char *, int, int64_t, int64_t, int64_t, float, int),
                         int (*progress)(void *, int), char *lang_out) {
    whisper_log_set(quiet, nullptr);
    whisper_context_params cp = whisper_context_default_params();
    cp.use_gpu = false;
    cp.flash_attn = false;
    whisper_context *c = whisper_init_from_buffer_with_params(const_cast<void *>(model), size, cp);
    if (!c) return -1;
    // The word timing needs to know the model's size.
    static const struct { int layers; whisper_alignment_heads_preset many, en; } kinds[] = {
        {4, WHISPER_AHEADS_TINY, WHISPER_AHEADS_TINY_EN}, {6, WHISPER_AHEADS_BASE, WHISPER_AHEADS_BASE_EN},
        {12, WHISPER_AHEADS_SMALL, WHISPER_AHEADS_SMALL_EN}, {24, WHISPER_AHEADS_MEDIUM, WHISPER_AHEADS_MEDIUM_EN}};
    for (auto &k : kinds) if (whisper_model_n_text_layer(c) == k.layers) {
        cp.dtw_token_timestamps = true;
        cp.dtw_aheads_preset = whisper_is_multilingual(c) ? k.many : k.en;
        whisper_free(c);
        c = whisper_init_from_buffer_with_params(const_cast<void *>(model), size, cp);
        if (!c) return -1;
        break;
    }
    Job job{ud, progress};
    whisper_full_params p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.n_threads = threads;
    p.language = whisper_is_multilingual(c) ? lang : "en";
    p.translate = translate != 0;
    p.token_timestamps = true;
    p.print_progress = p.print_realtime = p.print_special = p.print_timestamps = false;
    p.suppress_blank = true;
    if (prompt && *prompt) p.initial_prompt = prompt;
    p.progress_callback_user_data = &job;
    p.progress_callback = [](whisper_context *, whisper_state *, int pct, void *u) {
        Job *j = static_cast<Job *>(u);
        j->progress(j->ud, pct);
    };
    p.abort_callback_user_data = &job;
    p.abort_callback = [](void *u) { Job *j = static_cast<Job *>(u); return j->progress(j->ud, -1) != 0; };
    int r = whisper_full(c, p, pcm, n);
    for (int i = 0, n = r == 0 ? whisper_full_n_segments(c) : 0; i < n; i++)
        for (int k = 0, m = whisper_full_n_tokens(c, i); k < m; k++) {
            whisper_token_data d = whisper_full_get_token_data(c, i, k);
            if (d.id >= whisper_token_eot(c)) continue;
            const char *t = whisper_full_get_token_text(c, i, k);
            token(ud, t, (int)strlen(t), d.t_dtw, d.t0, d.t1, d.p, k == 0);
        }
    if (lang_out) {
        const char *l = whisper_lang_str(whisper_full_lang_id(c));
        strncpy(lang_out, l ? l : "", 7);
        lang_out[7] = 0;
    }
    whisper_free(c);
    if (r == 0) return 0;
    return progress(ud, -1) ? 1 : -2;
}
