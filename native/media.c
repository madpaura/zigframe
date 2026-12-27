#include "media.h"
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include <libavcodec/avcodec.h>
#include <libavdevice/avdevice.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavformat/avformat.h>
#include <libavutil/avstring.h>
#include <libavutil/display.h>
#include <libavutil/hwcontext.h>
#include <libavutil/imgutils.h>
#include <libavutil/intreadwrite.h>
#include <libavutil/opt.h>
#include <libavutil/pixdesc.h>
#include <libavutil/time.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>

static void set_err(char *err, int len, const char *what, int code) {
    if (!err || len <= 0) return;
    char b[AV_ERROR_MAX_STRING_SIZE] = "";
    if (code < 0) av_strerror(code, b, sizeof b);
    snprintf(err, len, "%s%s%s", what, *b ? ": " : "", b);
}

// The last thing FFmpeg complained about on this thread. Its error codes alone say little about a capture that ended.
static _Thread_local char said[256];
static void listen(void *ctx, int level, const char *fmt, va_list ap) {
    if (level <= AV_LOG_FATAL) { av_log_default_callback(ctx, level, fmt, ap); return; }
    if (level > AV_LOG_ERROR) return;
    int prefix = 1;
    av_log_format_line2(ctx, level, fmt, ap, said, sizeof said, &prefix);
    said[strcspn(said, "\r\n")] = 0;
}
void zr_why(int code, char *out, int len) {
    set_err(out, len, *said ? said : "no reason given", code);
    said[0] = 0;
}

void zr_init(void) {
    av_log_set_level(AV_LOG_FATAL);
    av_log_set_callback(listen);
    avdevice_register_all();
    // The AV1 encoder prints its settings unless told not to.
#ifdef _WIN32
    _putenv("SVT_LOG=1");
#else
    setenv("SVT_LOG", "1", 0);
#endif
}

/* ------------------------------------------------------------------ decode */

struct ZrDec {
    AVFormatContext *fmt;
    AVCodecContext *cc;
    AVFilterGraph *graph; AVFilterContext *sink;
    int si, rot, eof, live, still;
    double tb, start, fps;
    AVPacket *pkt;
    AVFrame *raw, *cur, *next;          // cur/next are converted, displayable
    double cur_pts, next_pts; int have_cur, have_next;
    struct SwsContext *sws; int sw, sh, sfmt, srange, scs;
};

static int video_rotation(AVStream *st) {
    const AVPacketSideData *sd = av_packet_side_data_get(st->codecpar->coded_side_data,
        st->codecpar->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    if (!sd || sd->size < 36) return 0;
    double a = av_display_rotation_get((const int32_t *)sd->data);
    if (isnan(a)) return 0;
    int r = ((int)lrint(-a / 90.0) % 4 + 4) % 4;   // clockwise quarter turns
    return r;
}

void zr_dec_close(ZrDec *d) {
    if (!d) return;
    avcodec_free_context(&d->cc);
    avformat_close_input(&d->fmt);
    avfilter_graph_free(&d->graph);
    av_packet_free(&d->pkt);
    av_frame_free(&d->raw); av_frame_free(&d->cur); av_frame_free(&d->next);
    sws_freeContext(d->sws);
    av_free(d);
}

ZrDec *zr_dec_open(const char *url, const char *format, const char *options, int threads, ZrInfo *info, char *err, int errlen) {
    int r; AVDictionary *opt = NULL;
    ZrDec *d = av_mallocz(sizeof *d);
    const AVInputFormat *in = NULL;
    if (format && *format) {
        in = av_find_input_format(format);
        if (!in) { set_err(err, errlen, "capture method not available", 0); av_free(d); return NULL; }
        d->live = 1;
        if (options) av_dict_parse_string(&opt, options, "=", ":", 0);
    }
    r = avformat_open_input(&d->fmt, url, in, &opt);
    av_dict_free(&opt);
    if (r < 0) { set_err(err, errlen, "cannot open", r); zr_dec_close(d); return NULL; }
    if (d->live) d->fmt->flags |= AVFMT_FLAG_NOBUFFER;
    if ((r = avformat_find_stream_info(d->fmt, NULL)) < 0) { set_err(err, errlen, "cannot read", r); zr_dec_close(d); return NULL; }

    if (info) {
        memset(info, 0, sizeof *info);
        info->has_audio = av_find_best_stream(d->fmt, AVMEDIA_TYPE_AUDIO, -1, -1, NULL, 0) >= 0;
        info->duration = d->fmt->duration > 0 ? d->fmt->duration / (double)AV_TIME_BASE : 0;
    }
    const AVCodec *codec = NULL;
    d->si = av_find_best_stream(d->fmt, AVMEDIA_TYPE_VIDEO, -1, -1, &codec, 0);
    if (d->si >= 0 && (d->fmt->streams[d->si]->disposition & AV_DISPOSITION_ATTACHED_PIC)) d->si = -1; // cover art
    if (d->si < 0 || !codec) { set_err(err, errlen, "no video in file", 0); zr_dec_close(d); return NULL; }
    AVStream *st = d->fmt->streams[d->si];
    d->cc = avcodec_alloc_context3(codec);
    avcodec_parameters_to_context(d->cc, st->codecpar);
    d->cc->pkt_timebase = st->time_base;
    d->cc->thread_count = threads;
    if (d->live) d->cc->thread_type = FF_THREAD_SLICE;
    if ((r = avcodec_open2(d->cc, codec, NULL)) < 0) { set_err(err, errlen, "cannot decode", r); zr_dec_close(d); return NULL; }
    d->tb = av_q2d(st->time_base);
    d->start = st->start_time != AV_NOPTS_VALUE ? st->start_time * d->tb : 0;
    d->rot = video_rotation(st);
    AVRational fr = av_guess_frame_rate(d->fmt, st, NULL);
    d->fps = fr.num && fr.den ? av_q2d(fr) : 30;
    d->still = !d->live && (strstr(d->fmt->iformat->name, "image2") || strstr(d->fmt->iformat->name, "_pipe"));
    if (info) {
        int sw = d->rot & 1;
        info->width  = sw ? st->codecpar->height : st->codecpar->width;
        info->height = sw ? st->codecpar->width : st->codecpar->height;
        info->fps = d->fps; info->is_still = d->still;
        av_strlcpy(info->codec, codec->name, sizeof info->codec);
    }
    d->pkt = av_packet_alloc(); d->raw = av_frame_alloc(); d->cur = av_frame_alloc(); d->next = av_frame_alloc();
    return d;
}

int zr_probe(const char *path, ZrInfo *info, char *err, int errlen) {
    ZrDec *d = zr_dec_open(path, NULL, NULL, 1, info, err, errlen);
    if (d) { zr_dec_close(d); return 0; }
    return info->has_audio ? 0 : -1;       // audio-only files are fine
}

static int desktop_frame(ZrDec *d) {
    int r = av_buffersink_get_frame(d->sink, d->raw);
    return r == AVERROR_EOF ? 0 : r < 0 ? r : 1;
}

// Pull the next decoded frame into d->raw. 1 ok, 0 end, <0 error.
static int pull(ZrDec *d) {
    int r, bad = 0;
    av_frame_unref(d->raw);
    if (d->graph) return desktop_frame(d);
    for (;;) {
        r = avcodec_receive_frame(d->cc, d->raw);
        if (r >= 0) return 1;
        if (r == AVERROR_EOF) return 0;
        if (r != AVERROR(EAGAIN)) return r;
        r = av_read_frame(d->fmt, d->pkt);
        if (r == AVERROR(EAGAIN)) { av_usleep(1000); continue; }
        if (r < 0) {
            if (d->live) return r;
            avcodec_send_packet(d->cc, NULL);   // drain
            continue;
        }
        if (d->pkt->stream_index == d->si) {
            r = avcodec_send_packet(d->cc, d->pkt);
            if (r < 0 && r != AVERROR(EAGAIN) && ++bad > 200) { av_packet_unref(d->pkt); return r; }
        }
        av_packet_unref(d->pkt);
    }
}

static void rot_plane(const uint8_t *s, int ss, int sw, int sh, uint8_t *t, int ts, int rot) {
    int dw = rot & 1 ? sh : sw, dh = rot & 1 ? sw : sh;
    for (int y = 0; y < dh; y++)
        for (int x = 0; x < dw; x++) {
            int sx, sy;
            if (rot == 1) { sx = y; sy = sh - 1 - x; }
            else if (rot == 2) { sx = sw - 1 - x; sy = sh - 1 - y; }
            else { sx = sw - 1 - y; sy = x; }
            t[y * ts + x] = s[sy * ss + sx];
        }
}

// raw -> dst as yuv420p, limited range, BT.709, rotated upright.
static int convert(ZrDec *d, AVFrame *dst) {
    AVFrame *f = d->raw;
    int full = f->color_range == AVCOL_RANGE_JPEG || f->format == AV_PIX_FMT_YUVJ420P || f->format == AV_PIX_FMT_YUVJ422P || f->format == AV_PIX_FMT_YUVJ444P;
    const AVPixFmtDescriptor *pd = av_pix_fmt_desc_get(f->format);
    int rgb = pd && (pd->flags & AV_PIX_FMT_FLAG_RGB);
    int cs = f->colorspace;
    if (cs == AVCOL_SPC_UNSPECIFIED || cs == AVCOL_SPC_RGB) cs = f->height >= 720 && !full ? AVCOL_SPC_BT709 : AVCOL_SPC_SMPTE170M;
    av_frame_unref(dst);
    if (f->format == AV_PIX_FMT_YUV420P && !full && cs == AVCOL_SPC_BT709 && !d->rot)
        return av_frame_ref(dst, f);

    if (!d->sws || d->sw != f->width || d->sh != f->height || d->sfmt != f->format || d->srange != full || d->scs != cs) {
        sws_freeContext(d->sws);
        d->sws = sws_alloc_context();
        av_opt_set_int(d->sws, "srcw", f->width, 0); av_opt_set_int(d->sws, "srch", f->height, 0);
        av_opt_set_int(d->sws, "src_format", f->format, 0);
        av_opt_set_int(d->sws, "dstw", f->width, 0); av_opt_set_int(d->sws, "dsth", f->height, 0);
        av_opt_set_int(d->sws, "dst_format", AV_PIX_FMT_YUV420P, 0);
        av_opt_set_int(d->sws, "sws_flags", SWS_BILINEAR | SWS_ACCURATE_RND, 0);
        av_opt_set_int(d->sws, "threads", d->live ? 2 : 0, 0);
        sws_setColorspaceDetails(d->sws, sws_getCoefficients(cs), full || rgb, sws_getCoefficients(SWS_CS_ITU709), 0, 0, 1 << 16, 1 << 16);
        int r = sws_init_context(d->sws, NULL, NULL);
        if (r < 0) return r;
        d->sw = f->width; d->sh = f->height; d->sfmt = f->format; d->srange = full; d->scs = cs;
    }
    AVFrame *o = av_frame_alloc();
    o->format = AV_PIX_FMT_YUV420P; o->width = f->width; o->height = f->height;
    int r = av_frame_get_buffer(o, 0);
    if (r >= 0) r = sws_scale_frame(d->sws, o, f);
    if (r >= 0 && d->rot) {
        AVFrame *q = av_frame_alloc();
        q->format = o->format;
        q->width = d->rot & 1 ? o->height : o->width; q->height = d->rot & 1 ? o->width : o->height;
        if ((r = av_frame_get_buffer(q, 0)) >= 0)
            for (int p = 0; p < 3; p++)
                rot_plane(o->data[p], o->linesize[p], p ? (o->width + 1) / 2 : o->width, p ? (o->height + 1) / 2 : o->height,
                          q->data[p], q->linesize[p], d->rot);
        av_frame_free(&o); o = q;
    }
    if (r >= 0) { av_frame_move_ref(dst, o); r = 0; }
    av_frame_free(&o);
    return r;
}

static void fill(const AVFrame *f, double pts, ZrFrame *out) {
    memset(out, 0, sizeof *out);
    out->is_bgra = f->format == AV_PIX_FMT_BGRA || f->format == AV_PIX_FMT_BGR0;
    for (int i = 0; i < 3; i++) { out->data[i] = f->data[i]; out->stride[i] = f->linesize[i]; }
    out->width = f->width; out->height = f->height; out->pts = pts;
}

static double raw_pts(ZrDec *d, double prev) {
    int64_t p = d->raw->best_effort_timestamp;
    return p == AV_NOPTS_VALUE ? prev + 1 / d->fps : p * d->tb - d->start;
}

int zr_dec_next(ZrDec *d, ZrFrame *out) {
    int r = pull(d);
    if (r <= 0) return r;
    d->cur_pts = raw_pts(d, d->cur_pts);
    if (d->raw->format == AV_PIX_FMT_BGRA || d->raw->format == AV_PIX_FMT_BGR0) { fill(d->raw, d->cur_pts, out); return 1; }
    if ((r = convert(d, d->cur)) < 0) return r;
    d->have_cur = 1;
    fill(d->cur, d->cur_pts, out);
    return 1;
}

int zr_dec_at(ZrDec *d, double t, ZrFrame *out) {
    int r;
    if (d->still && d->have_cur) { fill(d->cur, 0, out); return 1; }
    if (t < 0) t = 0;
    int back = d->have_cur && t < d->cur_pts - 1e-4;
    int fwd = 0;
    if (!back && d->have_next && t > d->next_pts + 0.5) {
        // Only jump forward if there is a keyframe between here and there.
        AVStream *st = d->fmt->streams[d->si];
        int i = av_index_search_timestamp(st, (int64_t)((t + d->start) / d->tb), AVSEEK_FLAG_BACKWARD);
        const AVIndexEntry *e = i >= 0 ? avformat_index_get_entry(st, i) : NULL;
        fwd = e ? e->timestamp * d->tb - d->start > d->next_pts : t > d->next_pts + 3;
    }
    if (!d->have_cur && t > 1) fwd = 1;
    if (back || fwd) {
        int64_t ts = (int64_t)((t + d->start) / d->tb);
        r = av_seek_frame(d->fmt, d->si, ts, AVSEEK_FLAG_BACKWARD);
        if (r < 0) r = av_seek_frame(d->fmt, d->si, 0, AVSEEK_FLAG_BACKWARD);
        if (r < 0) r = av_seek_frame(d->fmt, -1, 0, AVSEEK_FLAG_BYTE);
        avcodec_flush_buffers(d->cc);
        d->have_cur = d->have_next = d->eof = 0;
    }
    // Skip conversion for frames that will never be shown.
    AVFrame *pend = av_frame_alloc(); double pend_pts = 0; int have_pend = 0;
    r = 0;
    while (!d->eof && (!d->have_next || d->next_pts <= t + 1e-4)) {
        if (d->have_next) {
            FFSWAP(AVFrame *, d->cur, d->next); d->cur_pts = d->next_pts; d->have_cur = 1; d->have_next = 0;
        }
        r = pull(d);
        if (r <= 0) { d->eof = 1; break; }
        double p = raw_pts(d, have_pend ? pend_pts : d->cur_pts);
        if (p <= t + 1e-4) {
            av_frame_unref(pend); av_frame_move_ref(pend, d->raw); pend_pts = p; have_pend = 1;
            continue;
        }
        if (have_pend) {
            AVFrame *keep = av_frame_alloc(); av_frame_move_ref(keep, d->raw);
            av_frame_move_ref(d->raw, pend);
            if (convert(d, d->cur) >= 0) { d->cur_pts = pend_pts; d->have_cur = 1; }
            av_frame_unref(d->raw); av_frame_move_ref(d->raw, keep); av_frame_free(&keep);
            have_pend = 0;
        }
        if ((r = convert(d, d->next)) < 0) break;
        d->next_pts = p; d->have_next = 1;
    }
    if (have_pend) {
        av_frame_unref(d->raw); av_frame_move_ref(d->raw, pend);
        if (convert(d, d->cur) >= 0) { d->cur_pts = pend_pts; d->have_cur = 1; }
    }
    av_frame_free(&pend);
    if (d->have_cur) { fill(d->cur, d->cur_pts, out); return 1; }
    if (d->have_next) { fill(d->next, d->next_pts, out); return 1; }
    return r < 0 ? r : 0;
}

ZrDec *zr_desktop_open(int output, int fps, int x, int y, int w, int h, int cursor, char *err, int errlen) {
    const AVFilter *grab = avfilter_get_by_name("ddagrab");
    if (!grab) { set_err(err, errlen, "GPU desktop capture not available", 0); return NULL; }
    said[0] = 0;
    ZrDec *d = av_mallocz(sizeof *d);
    d->graph = avfilter_graph_alloc(); d->live = 1; d->fps = fps;
    char g[400], size[64] = "";
    if (w > 0 && h > 0) snprintf(size, sizeof size, ":video_size=%dx%d:offset_x=%d:offset_y=%d", w, h, x, y);
    snprintf(g, sizeof g, "ddagrab=output_idx=%d:framerate=%d:draw_mouse=%d%s,hwdownload,format=bgra,buffersink", output, fps, cursor, size);
    int r = avfilter_graph_parse2(d->graph, g, &(AVFilterInOut *){0}, &(AVFilterInOut *){0});
    if (r >= 0) r = avfilter_graph_config(d->graph, NULL);
    if (r < 0) { zr_why(r, err, errlen); zr_dec_close(d); return NULL; }
    for (unsigned i = 0; i < d->graph->nb_filters; i++)
        if (!strcmp(d->graph->filters[i]->filter->name, "buffersink")) d->sink = d->graph->filters[i];
    d->tb = av_q2d(av_buffersink_get_time_base(d->sink));
    d->raw = av_frame_alloc(); d->cur = av_frame_alloc(); d->next = av_frame_alloc(); d->pkt = av_packet_alloc();
    return d;
}

int zr_list_devices(const char *format, char *out, int outlen) {
    AVDeviceInfoList *l = NULL;
    out[0] = 0;
    const AVInputFormat *in = av_find_input_format(format);
    if (!in) return -1;
    int r = avdevice_list_input_sources(in, NULL, NULL, &l);
    if (r < 0) return r;
    for (int i = 0; i < l->nb_devices; i++) {
        AVDeviceInfo *v = l->devices[i];
        int vid = v->nb_media_types == 0;
        for (int k = 0; k < v->nb_media_types; k++) vid |= v->media_types[k] == AVMEDIA_TYPE_VIDEO;
        av_strlcatf(out, outlen, "%s\t%s\t%s\n", vid ? "V" : "A", v->device_name, v->device_description);
    }
    avdevice_free_list_devices(&l);
    return 0;
}

/* ------------------------------------------------------------------ encode */

struct ZrEnc {
    AVFormatContext *fmt;
    AVCodecContext *v, *a; AVStream *vs, *as;
    AVBufferRef *hwdev;
    AVFrame *vf, *af; AVPacket *pkt;
    int afill; int64_t apts, last;
    int header;
};

static void enc_free(ZrEnc *e) {
    if (!e) return;
    avcodec_free_context(&e->v); avcodec_free_context(&e->a);
    if (e->fmt) { if (e->fmt->pb) avio_closep(&e->fmt->pb); avformat_free_context(e->fmt); }
    av_buffer_unref(&e->hwdev);
    av_frame_free(&e->vf); av_frame_free(&e->af); av_packet_free(&e->pkt);
    av_free(e);
}

static int drain(ZrEnc *e, AVCodecContext *c, AVStream *s) {
    for (;;) {
        int r = avcodec_receive_packet(c, e->pkt);
        if (r == AVERROR(EAGAIN) || r == AVERROR_EOF) return 0;
        if (r < 0) return r;
        av_packet_rescale_ts(e->pkt, c->time_base, s->time_base);
        e->pkt->stream_index = s->index;
        if ((r = av_interleaved_write_frame(e->fmt, e->pkt)) < 0) return r;
    }
}

ZrEnc *zr_enc_open(const char *path, const ZrEncOpts *o, char *err, int errlen) {
    int r = 0; const char *what = "encoder setup failed"; AVDictionary *opt = NULL;
    ZrEnc *e = av_mallocz(sizeof *e);
    const AVCodec *c = avcodec_find_encoder_by_name(o->codec);
    #define IS(x) (strstr(o->codec, x) != NULL)
    int vaapi = IS("_vaapi"), hevc = IS("hevc") || IS("265"), av1 = IS("av1");
    if (!c) { what = "encoder not available"; goto fail; }
    if ((r = avformat_alloc_output_context2(&e->fmt, NULL, NULL, path)) < 0) goto fail;

    e->v = avcodec_alloc_context3(c);
    e->v->width = o->width; e->v->height = o->height;
    e->v->time_base = o->realtime ? (AVRational){1, 1000} : (AVRational){1, o->fps};
    e->v->framerate = (AVRational){o->fps, 1};
    e->v->sample_aspect_ratio = (AVRational){1, 1};
    e->v->color_range = AVCOL_RANGE_MPEG; e->v->colorspace = AVCOL_SPC_BT709;
    e->v->color_primaries = AVCOL_PRI_BT709; e->v->color_trc = AVCOL_TRC_BT709;
    e->v->gop_size = o->realtime ? o->fps : o->fps * 2;
    e->v->max_b_frames = o->realtime ? 0 : 2;
    if (e->fmt->oformat->flags & AVFMT_GLOBALHEADER) e->v->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    // GPU encoders need a slightly lower number for the same look.
    int q = av_clip(o->effort, 0, 2), crf = av_clip(o->crf, 10, 40), gq = FFMAX(crf - 1, 10);
    int64_t cap = o->realtime ? 0 : o->bitrate;
    int64_t br = (int64_t)((double)o->width * o->height * o->fps * 0.10);
    char num[16], gnum[16];
    snprintf(num, sizeof num, "%d", crf); snprintf(gnum, sizeof gnum, "%d", gq);
    // The same look has another number in every format; some GPUs count AV1 from 0 to 255.
    if (hevc) { snprintf(num, sizeof num, "%d", crf + 3); gq += 1; }
    if (av1) { snprintf(num, sizeof num, "%d", crf * 3 / 2); gq = IS("_nvenc") ? gq * 4 / 3 : gq * 5; }
    if (hevc || av1) snprintf(gnum, sizeof gnum, "%d", gq);
    if (cap > 0) {
        e->v->bit_rate = cap; e->v->rc_max_rate = cap * 2; e->v->rc_buffer_size = (int)FFMIN(cap * 3, INT32_MAX);
    }

    if (!strcmp(o->codec, "libx264")) {
        e->v->pix_fmt = AV_PIX_FMT_YUV420P;
        static const char *pre[] = {"superfast", "veryfast", "medium"};
        av_dict_set(&opt, "preset", o->realtime ? "ultrafast" : pre[q], 0);
        if (cap > 0) e->v->qmin = 14;  // simple pictures may stay well under the limit
        else av_dict_set(&opt, "crf", num, 0);
        // Slice threads keep nothing back, so a sparse recording still reaches the disk at once.
        if (o->realtime) av_dict_set(&opt, "x264-params", "scenecut=0:rc-lookahead=0:sync-lookahead=0:sliced-threads=1", 0);
    } else if (!strcmp(o->codec, "libx265")) {
        e->v->pix_fmt = AV_PIX_FMT_YUV420P;
        static const char *pre[] = {"superfast", "veryfast", "fast"};
        av_dict_set(&opt, "preset", pre[q], 0);
        if (cap <= 0) av_dict_set(&opt, "crf", num, 0);
        av_dict_set(&opt, "x265-params", "log-level=error:open-gop=0", 0);
    } else if (!strcmp(o->codec, "libsvtav1")) {
        e->v->pix_fmt = AV_PIX_FMT_YUV420P;
        static const char *pre[] = {"11", "9", "7"};
        av_dict_set(&opt, "preset", pre[q], 0);
        if (cap > 0) { e->v->rc_max_rate = 0; e->v->rc_buffer_size = 0; }
        else av_dict_set(&opt, "crf", num, 0);
        // scm: made for text and flat colours.
        av_dict_set(&opt, "svtav1-params", "tune=2:scm=1", 0);
    } else if (IS("_nvenc")) {
        e->v->pix_fmt = AV_PIX_FMT_YUV420P;
        static const char *pre[] = {"p2", "p4", "p6"};
        av_dict_set(&opt, "preset", o->realtime ? "p1" : pre[q], 0);
        av_dict_set(&opt, "tune", o->realtime ? "ll" : "hq", 0);
        av_dict_set(&opt, "rc", "vbr", 0);
        if (cap <= 0) {
            av_dict_set(&opt, "cq", gnum, 0);
            e->v->bit_rate = 0; e->v->rc_max_rate = br * 4; e->v->rc_buffer_size = (int)FFMIN(br * 8, INT32_MAX);
        }
    } else if (IS("_amf")) {
        e->v->pix_fmt = AV_PIX_FMT_NV12;
        av_dict_set(&opt, "usage", o->realtime ? "lowlatency_high_quality" : "transcoding", 0);
        av_dict_set(&opt, "quality", o->realtime || q == 0 ? "speed" : q == 1 ? "balanced" : "quality", 0);
        av_dict_set(&opt, "rc", cap > 0 ? "vbr_peak" : "cqp", 0);
        if (cap <= 0) { av_dict_set(&opt, "qp_i", gnum, 0); av_dict_set(&opt, "qp_p", gnum, 0); }
        e->v->max_b_frames = 0;
    } else if (IS("_mf")) {
        e->v->pix_fmt = AV_PIX_FMT_NV12;
        av_dict_set(&opt, "hw_encoding", "1", 0);
        av_dict_set(&opt, "rate_control", "u_vbr", 0);
        av_dict_set(&opt, "scenario", o->realtime ? "display_remoting" : "archive", 0);
        // No constant-quality mode here: turn the number into a rate, halving every 6 steps.
        if (cap <= 0) e->v->bit_rate = (int64_t)(br * (av1 || hevc ? 1.0 : 1.5) * pow(2.0, (18 - crf) / 6.0));
        e->v->max_b_frames = 0;
    } else if (IS("_videotoolbox")) {
        e->v->pix_fmt = AV_PIX_FMT_NV12;
        av_dict_set(&opt, "realtime", o->realtime ? "1" : "0", 0);
        if (o->realtime) av_dict_set(&opt, "prio_speed", "1", 0);
        // Quality runs from 1 to 100 here, and more is better.
        if (cap <= 0) { e->v->flags |= AV_CODEC_FLAG_QSCALE; e->v->global_quality = av_clip(110 - 2 * crf, 30, 90) * FF_QP2LAMBDA; }
        if (o->realtime) e->v->max_b_frames = 0;
    } else if (vaapi) {
        what = "GPU encoder not available";
        if ((r = av_hwdevice_ctx_create(&e->hwdev, AV_HWDEVICE_TYPE_VAAPI, o->device, NULL, 0)) < 0) goto fail;
        AVBufferRef *fr = av_hwframe_ctx_alloc(e->hwdev);
        AVHWFramesContext *h = (AVHWFramesContext *)fr->data;
        h->format = AV_PIX_FMT_VAAPI; h->sw_format = AV_PIX_FMT_NV12;
        h->width = o->width; h->height = o->height; h->initial_pool_size = 20;
        if ((r = av_hwframe_ctx_init(fr)) < 0) { av_buffer_unref(&fr); goto fail; }
        e->v->hw_frames_ctx = fr;
        e->v->pix_fmt = AV_PIX_FMT_VAAPI;
        av_dict_set(&opt, "rc_mode", cap > 0 ? "VBR" : "CQP", 0);
        // Measured on Intel graphics: H.264 looks like x264 three steps up, at three quarters of the size.
        if (cap <= 0) e->v->global_quality = hevc || av1 || o->realtime ? gq : gq + 3;
        e->v->max_b_frames = 0;
    }
    if ((r = avcodec_open2(e->v, c, &opt)) < 0) { what = "encoder failed to start"; goto fail; }
    av_dict_free(&opt);
    e->vs = avformat_new_stream(e->fmt, NULL);
    avcodec_parameters_from_context(e->vs->codecpar, e->v);
    // Apple players only know HEVC under this name.
    if (hevc && !strcmp(e->fmt->oformat->name, "mp4")) e->vs->codecpar->codec_tag = MKTAG('h', 'v', 'c', '1');
    e->vs->time_base = e->v->time_base; e->vs->avg_frame_rate = e->v->framerate;

    if (o->audio) {
        const AVCodec *ac = avcodec_find_encoder(AV_CODEC_ID_AAC);
        e->a = avcodec_alloc_context3(ac);
        e->a->sample_rate = 48000; e->a->sample_fmt = AV_SAMPLE_FMT_FLTP; e->a->bit_rate = o->audio_bitrate > 0 ? o->audio_bitrate : 320000;
        av_channel_layout_default(&e->a->ch_layout, 2);
        e->a->time_base = (AVRational){1, 48000};
        if (e->fmt->oformat->flags & AVFMT_GLOBALHEADER) e->a->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
        if ((r = avcodec_open2(e->a, ac, NULL)) < 0) { what = "audio encoder failed"; goto fail; }
        e->as = avformat_new_stream(e->fmt, NULL);
        avcodec_parameters_from_context(e->as->codecpar, e->a);
        e->as->time_base = e->a->time_base;
        e->af = av_frame_alloc();
        e->af->format = AV_SAMPLE_FMT_FLTP; e->af->nb_samples = e->a->frame_size; e->af->sample_rate = 48000;
        av_channel_layout_default(&e->af->ch_layout, 2);
        av_frame_get_buffer(e->af, 0);
    }
    e->vf = av_frame_alloc();
    e->vf->format = vaapi ? AV_PIX_FMT_NV12 : e->v->pix_fmt;
    e->vf->width = o->width; e->vf->height = o->height;
    e->vf->color_range = AVCOL_RANGE_MPEG; e->vf->colorspace = AVCOL_SPC_BT709;
    if ((r = av_frame_get_buffer(e->vf, 0)) < 0) goto fail;
    e->pkt = av_packet_alloc(); e->last = -1;
    if ((r = avio_open(&e->fmt->pb, path, AVIO_FLAG_WRITE)) < 0) { what = "cannot write file"; goto fail; }
    if (o->realtime) {  // lose at most a second on a crash
        av_dict_set(&opt, "cluster_time_limit", "1000", 0);
        e->fmt->flags |= AVFMT_FLAG_FLUSH_PACKETS;
    }
    else av_dict_set(&opt, "movflags", "+faststart", 0);
    r = avformat_write_header(e->fmt, &opt);
    av_dict_free(&opt);
    if (r < 0) { what = "cannot write file"; goto fail; }
    e->header = 1;
    return e;
fail:
    set_err(err, errlen, what, r);
    av_dict_free(&opt);
    enc_free(e);
    return NULL;
}

int zr_enc_video(ZrEnc *e, const uint8_t *const data[3], const int stride[3], int64_t pts) {
    int r, w = e->vf->width, h = e->vf->height, cw = (w + 1) / 2, ch = (h + 1) / 2;
    if ((r = av_frame_make_writable(e->vf)) < 0) return r;
    av_image_copy_plane(e->vf->data[0], e->vf->linesize[0], data[0], stride[0], w, h);
    if (e->vf->format == AV_PIX_FMT_YUV420P) {
        for (int p = 1; p < 3; p++) av_image_copy_plane(e->vf->data[p], e->vf->linesize[p], data[p], stride[p], cw, ch);
    } else {
        for (int y = 0; y < ch; y++) {
            uint8_t *restrict o = e->vf->data[1] + y * e->vf->linesize[1];
            const uint8_t *restrict u = data[1] + y * stride[1], *restrict v = data[2] + y * stride[2];
            for (int x = 0; x < cw; x++) { o[2 * x] = u[x]; o[2 * x + 1] = v[x]; }
        }
    }
    if (pts <= e->last) pts = e->last + 1;
    e->last = pts;
    if (e->hwdev) {
        AVFrame *hw = av_frame_alloc();
        r = av_hwframe_get_buffer(e->v->hw_frames_ctx, hw, 0);
        if (r >= 0) r = av_hwframe_transfer_data(hw, e->vf, 0);
        if (r >= 0) { av_frame_copy_props(hw, e->vf); hw->pts = pts; r = avcodec_send_frame(e->v, hw); }
        av_frame_free(&hw);
    } else {
        e->vf->pts = pts;
        r = avcodec_send_frame(e->v, e->vf);
    }
    return r < 0 ? r : drain(e, e->v, e->vs);
}

int zr_enc_audio(ZrEnc *e, const float *in, int n) {
    int r;
    while (n > 0) {
        if (!e->afill && (r = av_frame_make_writable(e->af)) < 0) return r;
        int k = FFMIN(n, e->af->nb_samples - e->afill);
        float *l = (float *)e->af->data[0] + e->afill, *rr = (float *)e->af->data[1] + e->afill;
        for (int i = 0; i < k; i++) { l[i] = in[2 * i]; rr[i] = in[2 * i + 1]; }
        in += 2 * k; n -= k; e->afill += k;
        if (e->afill == e->af->nb_samples) {
            e->af->pts = e->apts; e->apts += e->afill; e->afill = 0;
            if ((r = avcodec_send_frame(e->a, e->af)) < 0 || (r = drain(e, e->a, e->as)) < 0) return r;
        }
    }
    return 0;
}

int zr_enc_close(ZrEnc *e) {
    int r = 0, k;
    if (!e) return 0;
    if (e->a) {
        if (e->afill) {
            static const float zero[2 * 1024];
            if ((k = zr_enc_audio(e, zero, FFMIN(1024, e->af->nb_samples - e->afill))) < 0) r = k;
        }
        avcodec_send_frame(e->a, NULL);
        if ((k = drain(e, e->a, e->as)) < 0) r = k;
    }
    avcodec_send_frame(e->v, NULL);
    if ((k = drain(e, e->v, e->vs)) < 0) r = k;
    if ((k = av_write_trailer(e->fmt)) < 0) r = k;
    if (e->fmt->pb && e->fmt->pb->error < 0) r = e->fmt->pb->error;
    enc_free(e);
    return r;
}

/* ------------------------------------------------------------------- audio */

static void wav_header(uint8_t *h, uint32_t bytes) {
    memcpy(h, "RIFF", 4); AV_WL32(h + 4, bytes + 36); memcpy(h + 8, "WAVEfmt ", 8);
    AV_WL32(h + 16, 16); AV_WL16(h + 20, 1); AV_WL16(h + 22, 2); AV_WL32(h + 24, 48000);
    AV_WL32(h + 28, 192000); AV_WL16(h + 32, 4); AV_WL16(h + 34, 16); memcpy(h + 36, "data", 4); AV_WL32(h + 40, bytes);
}

int zr_extract_audio(const char *in, const char *out_wav, int (*progress)(void *, double), void *ud, char *err, int errlen) {
    AVFormatContext *f = NULL; AVCodecContext *c = NULL; SwrContext *s = NULL; AVIOContext *io = NULL;
    AVPacket *pkt = av_packet_alloc(); AVFrame *fr = av_frame_alloc(); uint8_t *buf = NULL; unsigned bufsz = 0;
    AVChannelLayout st = AV_CHANNEL_LAYOUT_STEREO; const AVCodec *codec; uint8_t h[44]; int64_t bytes = 0; int r, si, n = 0;
    if ((r = avformat_open_input(&f, in, NULL, NULL)) < 0 || (r = avformat_find_stream_info(f, NULL)) < 0) goto end;
    if ((r = si = av_find_best_stream(f, AVMEDIA_TYPE_AUDIO, -1, -1, &codec, 0)) < 0) goto end;
    c = avcodec_alloc_context3(codec);
    avcodec_parameters_to_context(c, f->streams[si]->codecpar);
    c->pkt_timebase = f->streams[si]->time_base;
    if ((r = avcodec_open2(c, codec, NULL)) < 0) goto end;
    if ((r = avio_open(&io, out_wav, AVIO_FLAG_WRITE)) < 0) goto end;
    wav_header(h, 0); avio_write(io, h, 44);
    // Line audio up with the video stream's own start.
    int vi = av_find_best_stream(f, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
    double t0 = 0; AVStream *as = f->streams[si];
    if (vi >= 0 && f->streams[vi]->start_time != AV_NOPTS_VALUE) t0 = f->streams[vi]->start_time * av_q2d(f->streams[vi]->time_base);
    else if (as->start_time != AV_NOPTS_VALUE) t0 = as->start_time * av_q2d(as->time_base);
    int first = 1, flush = 0; int64_t skip = 0;
    while (!flush) {
        r = av_read_frame(f, pkt);
        if (r < 0) { flush = 1; avcodec_send_packet(c, NULL); }
        else { int mine = pkt->stream_index == si; if (mine) avcodec_send_packet(c, pkt); av_packet_unref(pkt); if (!mine) continue; }
        while (avcodec_receive_frame(c, fr) >= 0) {
            if (!s) {
                if (fr->ch_layout.order == AV_CHANNEL_ORDER_UNSPEC) av_channel_layout_default(&fr->ch_layout, fr->ch_layout.nb_channels);
                if ((r = swr_alloc_set_opts2(&s, &st, AV_SAMPLE_FMT_S16, 48000, &fr->ch_layout, fr->format, fr->sample_rate, 0, NULL)) < 0 || (r = swr_init(s)) < 0) goto end;
            }
            double t = fr->best_effort_timestamp == AV_NOPTS_VALUE ? 0 : fr->best_effort_timestamp * av_q2d(as->time_base) - t0;
            if (first) {
                first = 0;
                int64_t lead = (int64_t)(t * 48000);
                if (lead < 0) skip = -lead;
                static const uint8_t zero[4096];
                for (int64_t b = FFMIN(lead, 48000LL * 600) * 4; b > 0; b -= sizeof zero) { int k = (int)FFMIN(b, (int64_t)sizeof zero); avio_write(io, zero, k); bytes += k; }
            }
            int cap = swr_get_out_samples(s, fr->nb_samples);
            av_fast_malloc(&buf, &bufsz, cap * 4 + 64);
            int k = swr_convert(s, &buf, cap, (const uint8_t **)fr->extended_data, fr->nb_samples);
            if (k > 0) { int d = (int)FFMIN(skip, (int64_t)k); skip -= d; avio_write(io, buf + d * 4, (k - d) * 4); bytes += (k - d) * 4; }
            if (progress && !(n++ & 63) && progress(ud, f->duration > 0 ? t / (f->duration / 1e6) : 0)) { r = AVERROR_EXIT; goto end; }
        }
    }
    if (s) {
        av_fast_malloc(&buf, &bufsz, 4096 * 4);
        int k; while ((k = swr_convert(s, &buf, 4096, NULL, 0)) > 0) { avio_write(io, buf, k * 4); bytes += k * 4; }
    }
    wav_header(h, (uint32_t)FFMIN(bytes, (int64_t)UINT32_MAX - 64));
    avio_seek(io, 0, SEEK_SET); avio_write(io, h, 44);
    r = io->error < 0 ? io->error : 0;
end:
    if (r < 0) set_err(err, errlen, "cannot read audio", r);
    if (io) { int k = avio_closep(&io); if (r >= 0 && k < 0) { r = k; set_err(err, errlen, "cannot write audio", r); } }
    av_free(buf); swr_free(&s); avcodec_free_context(&c); avformat_close_input(&f); av_packet_free(&pkt); av_frame_free(&fr);
    return r;
}

/* ------------------------------------------------------------------ pixels */

#define INL static inline __attribute__((always_inline))

INL void to_yuv(const uint8_t *src, int ss, int R, uint8_t *const dst[3], const int ds[3], int w, int y0, int y1) {
    const int B = 2 - R;
    for (int y = y0; y < y1; y++) {
        const uint8_t *restrict s = src + (ptrdiff_t)y * ss; uint8_t *restrict o = dst[0] + (ptrdiff_t)y * ds[0];
        for (int x = 0; x < w; x++)  // 15-bit BT.709 limited
            o[x] = (uint8_t)((5983 * s[4 * x + R] + 20127 * s[4 * x + 1] + 2032 * s[4 * x + B] + (16 << 15) + 16384) >> 15);
    }
    for (int y = y0; y < y1; y += 2) {
        const uint8_t *restrict a = src + (ptrdiff_t)y * ss, *restrict b = y + 1 < y1 ? a + ss : a;
        uint8_t *restrict u = dst[1] + (ptrdiff_t)(y / 2) * ds[1], *restrict v = dst[2] + (ptrdiff_t)(y / 2) * ds[2];
        for (int x = 0; x < w / 2; x++) {
            int r = a[8 * x + R] + a[8 * x + 4 + R] + b[8 * x + R] + b[8 * x + 4 + R];
            int g = a[8 * x + 1] + a[8 * x + 5] + b[8 * x + 1] + b[8 * x + 5];
            int l = a[8 * x + B] + a[8 * x + 4 + B] + b[8 * x + B] + b[8 * x + 4 + B];
            u[x] = (uint8_t)((-3298 * r - 11094 * g + 14392 * l + (128 << 17) + 65536) >> 17);
            v[x] = (uint8_t)((14392 * r - 13073 * g - 1319 * l + (128 << 17) + 65536) >> 17);
        }
    }
}

INL uint8_t c8(int v) { return v < 0 ? 0 : v > 255 ? 255 : v; }

INL void to_rgba(const uint8_t *const src[3], const int ss[3], uint8_t *dst, int ds, int w, int y0, int y1) {
    for (int y = y0; y < y1; y++) {
        const uint8_t *restrict Y = src[0] + (ptrdiff_t)y * ss[0], *restrict U = src[1] + (ptrdiff_t)(y / 2) * ss[1], *restrict V = src[2] + (ptrdiff_t)(y / 2) * ss[2];
        uint8_t *restrict o = dst + (ptrdiff_t)y * ds;
        for (int i = 0; i < w / 2; i++) {
            int u = U[i] - 128, v = V[i] - 128;
            int r = 14686 * v + 4096, g = -1747 * u - 4366 * v + 4096, b = 17305 * u + 4096;
            for (int k = 0; k < 2; k++) {
                int l = 9539 * (Y[2 * i + k] - 16);
                o[8 * i + 4 * k] = c8((l + r) >> 13); o[8 * i + 4 * k + 1] = c8((l + g) >> 13);
                o[8 * i + 4 * k + 2] = c8((l + b) >> 13); o[8 * i + 4 * k + 3] = 255;
            }
        }
    }
}

#ifdef __aarch64__
void zr_bgra_to_yuv(const uint8_t *s, int ss, int rgb_order, uint8_t *const d[3], const int ds[3], int w, int a, int b) {
    if (rgb_order) to_yuv(s, ss, 0, d, ds, w, a, b); else to_yuv(s, ss, 2, d, ds, w, a, b);
}
void zr_yuv_to_rgba(const uint8_t *const s[3], const int ss[3], uint8_t *d, int ds, int w, int a, int b) { to_rgba(s, ss, d, ds, w, a, b); }
#else
// Two builds of each loop (baseline and AVX2), picked at run time.
#define AVX __attribute__((target("avx2,fma"), noinline))
AVX static void to_yuv_avx(const uint8_t *s, int ss, int r, uint8_t *const d[3], const int ds[3], int w, int a, int b) { if (r) to_yuv(s, ss, 2, d, ds, w, a, b); else to_yuv(s, ss, 0, d, ds, w, a, b); }
AVX static void to_rgba_avx(const uint8_t *const s[3], const int ss[3], uint8_t *d, int ds, int w, int a, int b) { to_rgba(s, ss, d, ds, w, a, b); }

void zr_bgra_to_yuv(const uint8_t *s, int ss, int rgb_order, uint8_t *const d[3], const int ds[3], int w, int a, int b) {
    if (__builtin_cpu_supports("avx2")) to_yuv_avx(s, ss, !rgb_order, d, ds, w, a, b);
    else if (rgb_order) to_yuv(s, ss, 0, d, ds, w, a, b); else to_yuv(s, ss, 2, d, ds, w, a, b);
}
void zr_yuv_to_rgba(const uint8_t *const s[3], const int ss[3], uint8_t *d, int ds, int w, int a, int b) {
    if (__builtin_cpu_supports("avx2")) to_rgba_avx(s, ss, d, ds, w, a, b); else to_rgba(s, ss, d, ds, w, a, b);
}
#endif
