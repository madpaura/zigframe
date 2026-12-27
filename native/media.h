// Thin C layer over FFmpeg. Everything the Rust side needs, nothing else.
#pragma once
#include <stdint.h>

typedef struct ZrInfo {
    int width, height;      // after rotation; 0 when there is no video
    double fps, duration;   // seconds
    int has_audio, is_still;
    char codec[32];
} ZrInfo;

typedef struct ZrFrame {
    const uint8_t *data[3];
    int stride[3];
    int width, height;
    double pts;             // seconds from start of file
    int is_bgra;            // 1: packed 4-byte in data[0] ; 0: yuv420p limited BT.709
} ZrFrame;

typedef struct ZrDec ZrDec;
typedef struct ZrEnc ZrEnc;

void zr_init(void);
void zr_why(int code, char *out, int len);             // what went wrong last on this thread
int  zr_probe(const char *path, ZrInfo *info, char *err, int errlen);

// format/options are only for capture devices ("v4l2", "dshow", "gdigrab"); options is "k=v:k=v".
ZrDec *zr_dec_open(const char *url, const char *format, const char *options, int threads, ZrInfo *info, char *err, int errlen);
int  zr_dec_next(ZrDec *d, ZrFrame *out);              // 1 frame, 0 end, <0 error
int  zr_dec_at(ZrDec *d, double t, ZrFrame *out);      // frame visible at time t
void zr_dec_close(ZrDec *d);

// Windows desktop duplication (GPU capture).
ZrDec *zr_desktop_open(int output, int fps, int x, int y, int w, int h, int cursor, char *err, int errlen);

int zr_list_devices(const char *format, char *out, int outlen); // "V|A \t name \t description \n"

typedef struct ZrEncOpts {
    int width, height, fps;
    int realtime;           // 1: recording (ms timestamps, short GOP) ; 0: export
    int crf;                // constant quality, lower is better (about 16 to 32)
    int effort;             // 0 fast, 1 normal, 2 smallest file
    int64_t bitrate;        // aim for this many bits per second instead, 0 = off
    int audio_bitrate;
    int audio;              // add 48k stereo AAC track
    const char *codec;      // libx264, h264_nvenc, h264_vaapi, h264_amf, h264_mf
    const char *device;     // vaapi render node
} ZrEncOpts;
ZrEnc *zr_enc_open(const char *path, const ZrEncOpts *o, char *err, int errlen);
int  zr_enc_video(ZrEnc *e, const uint8_t *const data[3], const int stride[3], int64_t pts); // ms if realtime, else frame number
int  zr_enc_audio(ZrEnc *e, const float *interleaved, int frames);
int  zr_enc_close(ZrEnc *e);

// Decode any audio to a 48k stereo s16 WAV. progress returns non-zero to cancel.
int zr_extract_audio(const char *in, const char *out_wav, int (*progress)(void *, double), void *ud, char *err, int errlen);

// Pixel helpers; rows [y0,y1), y0 and y1 even (or y1 == h).
void zr_bgra_to_yuv(const uint8_t *src, int sstride, int rgb_order, uint8_t *const dst[3], const int dstride[3], int w, int y0, int y1);
void zr_yuv_to_rgba(const uint8_t *const src[3], const int sstride[3], uint8_t *dst, int dstride, int w, int y0, int y1);
