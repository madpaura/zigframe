// Wayland screen capture: reads frames from the PipeWire node handed out by the desktop portal.
// libpipewire is loaded at run time so the app also starts on systems without it.
#include <dlfcn.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <pipewire/pipewire.h>
#include <spa/param/video/format-utils.h>
#include <spa/param/param.h>
#include <spa/param/props.h>

#define FNS(X) X(pw_init) X(pw_thread_loop_new) X(pw_thread_loop_get_loop) X(pw_thread_loop_start) X(pw_thread_loop_stop) \
    X(pw_thread_loop_lock) X(pw_thread_loop_unlock) X(pw_thread_loop_destroy) X(pw_context_new) X(pw_context_connect_fd) \
    X(pw_context_destroy) X(pw_core_disconnect) X(pw_stream_new) X(pw_stream_add_listener) X(pw_stream_connect) \
    X(pw_stream_destroy) X(pw_stream_dequeue_buffer) X(pw_stream_queue_buffer) X(pw_stream_update_params) X(pw_properties_new)
#define DECL(f) static __typeof__(f) *p_##f;
FNS(DECL)

typedef struct {
    struct pw_thread_loop *loop; struct pw_context *ctx; struct pw_core *core; struct pw_stream *stream;
    struct spa_hook hook; struct spa_video_info_raw fmt; int have_fmt;
    pthread_mutex_t mu; pthread_cond_t cv;
    uint8_t *buf; size_t cap; int w, h, rgb; uint64_t seq, seen; int failed;
    int ptr, ptr_text; double px, py; uint64_t pseq, pseen;  // pointer: 0 no data, 1 visible, 2 hidden
} ZrPw;

static int load(void) {
    static int state;
    if (state) return state > 0;
    void *l = dlopen("libpipewire-0.3.so.0", RTLD_NOW | RTLD_GLOBAL);
    state = -1;
    if (!l) return 0;
#define GET(f) if (!(p_##f = (__typeof__(f) *)dlsym(l, #f))) return 0;
    FNS(GET)
    p_pw_init(NULL, NULL);
    state = 1;
    return 1;
}

static void on_state(void *ud, enum pw_stream_state old, enum pw_stream_state st, const char *err) {
    ZrPw *p = ud; (void)old; (void)err;
    if (st == PW_STREAM_STATE_ERROR || (st == PW_STREAM_STATE_UNCONNECTED && p->have_fmt)) {
        pthread_mutex_lock(&p->mu); p->failed = 1; pthread_cond_broadcast(&p->cv); pthread_mutex_unlock(&p->mu);
    }
}

static void on_param(void *ud, uint32_t id, const struct spa_pod *param) {
    ZrPw *p = ud;
    if (!param || id != SPA_PARAM_Format) return;
    uint32_t mt, ms;
    if (spa_format_parse(param, &mt, &ms) < 0 || mt != SPA_MEDIA_TYPE_video || ms != SPA_MEDIA_SUBTYPE_raw) return;
    if (spa_format_video_raw_parse(param, &p->fmt) < 0) return;
    p->have_fmt = 1;
    uint8_t b[1024]; struct spa_pod_builder pb = SPA_POD_BUILDER_INIT(b, sizeof b);
    const struct spa_pod *ps[3];
    ps[0] = spa_pod_builder_add_object(&pb, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
        SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(4, 2, 16),
        SPA_PARAM_BUFFERS_dataType, SPA_POD_CHOICE_FLAGS_Int((1 << SPA_DATA_MemPtr) | (1 << SPA_DATA_MemFd)));
    ps[1] = spa_pod_builder_add_object(&pb, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
        SPA_PARAM_META_type, SPA_POD_Id(SPA_META_VideoCrop), SPA_PARAM_META_size, SPA_POD_Int(sizeof(struct spa_meta_region)));
#define CURSOR_SIZE(w) (int)(sizeof(struct spa_meta_cursor) + sizeof(struct spa_meta_bitmap) + (w) * (w) * 4)
    ps[2] = spa_pod_builder_add_object(&pb, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
        SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Cursor),
        SPA_PARAM_META_size, SPA_POD_CHOICE_RANGE_Int(CURSOR_SIZE(64), CURSOR_SIZE(1), CURSOR_SIZE(384)));
    p_pw_stream_update_params(p->stream, ps, 3);
}

// A text cursor is narrow with its hot spot in the middle; everything else is shown as an arrow.
static int looks_like_text(const struct spa_meta_cursor *c, size_t room) {
    if (c->bitmap_offset < sizeof *c || c->bitmap_offset + sizeof(struct spa_meta_bitmap) > room) return -1;
    const struct spa_meta_bitmap *m = SPA_PTROFF(c, c->bitmap_offset, struct spa_meta_bitmap);
    int w = m->size.width, h = m->size.height, x0 = w, x1 = -1, y0 = h, y1 = -1;
    if (w <= 0 || h <= 0 || w > 512 || h > 512 || m->stride < w * 4 || c->bitmap_offset + (size_t)m->offset + (size_t)m->stride * h > room) return -1;
    const uint8_t *px = SPA_PTROFF(m, m->offset, const uint8_t);
    for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) if (px[y * m->stride + x * 4 + 3] > 100) {
        if (x < x0) x0 = x;
        if (x > x1) x1 = x;
        if (y < y0) y0 = y;
        if (y > y1) y1 = y;
    }
    return x1 >= x0 && (x1 - x0 + 1) * 2 <= y1 - y0 + 2 && c->hotspot.x > x0 && c->hotspot.x < x1;
}

static void read_pointer(ZrPw *p, struct spa_buffer *b) {
    struct spa_meta *m = spa_buffer_find_meta(b, SPA_META_Cursor);
    if (!m || m->size < sizeof(struct spa_meta_cursor) || !p->fmt.size.width) return;
    const struct spa_meta_cursor *c = m->data;
    struct spa_meta_region *r = spa_buffer_find_meta_data(b, SPA_META_VideoCrop, sizeof *r);
    double ox = 0, oy = 0, w = p->fmt.size.width, h = p->fmt.size.height;
    if (r && r->region.size.width && r->region.size.height) {
        ox = r->region.position.x; oy = r->region.position.y; w = r->region.size.width; h = r->region.size.height;
    }
    int text = c->id && c->bitmap_offset ? looks_like_text(c, m->size) : -1;
    pthread_mutex_lock(&p->mu);
    p->ptr = c->id ? 1 : 2;
    if (c->id) { p->px = (c->position.x - ox) / w; p->py = (c->position.y - oy) / h; }
    if (text >= 0) p->ptr_text = text;
    p->pseq++;
    pthread_cond_broadcast(&p->cv);
    pthread_mutex_unlock(&p->mu);
}

static void on_process(void *ud) {
    ZrPw *p = ud; struct pw_buffer *b = NULL, *n;
    while ((n = p_pw_stream_dequeue_buffer(p->stream))) {
        read_pointer(p, n->buffer);
        // Buffers without a picture only carry a pointer move.
        struct spa_chunk *c = n->buffer->datas[0].chunk;
        if (c->size == 0 || (c->flags & SPA_CHUNK_FLAG_CORRUPTED)) { p_pw_stream_queue_buffer(p->stream, n); continue; }
        if (b) p_pw_stream_queue_buffer(p->stream, b);
        b = n;
    }
    if (!b) return;
    struct spa_data *d = &b->buffer->datas[0];
    if (d->data && d->chunk->size > 0 && !(d->chunk->flags & SPA_CHUNK_FLAG_CORRUPTED)) {
        int x = 0, y = 0, w = p->fmt.size.width, h = p->fmt.size.height;
        struct spa_meta_region *c = spa_buffer_find_meta_data(b->buffer, SPA_META_VideoCrop, sizeof *c);
        if (c && c->region.size.width > 0 && c->region.size.height > 0
            && c->region.position.x + c->region.size.width <= (uint32_t)w && c->region.position.y + c->region.size.height <= (uint32_t)h) {
            x = c->region.position.x; y = c->region.position.y; w = c->region.size.width; h = c->region.size.height;
        }
        int stride = d->chunk->stride ? d->chunk->stride : p->fmt.size.width * 4;
        const uint8_t *s = (const uint8_t *)d->data + d->chunk->offset;
        if (stride > 0 && (uint64_t)d->chunk->offset + (uint64_t)stride * (y + h) <= d->maxsize + (uint64_t)stride - (uint64_t)w * 4) {
            pthread_mutex_lock(&p->mu);
            size_t need = (size_t)w * h * 4;
            if (p->cap < need) { free(p->buf); p->buf = malloc(need); p->cap = need; }
            for (int i = 0; i < h; i++) memcpy(p->buf + (size_t)i * w * 4, s + (size_t)(y + i) * stride + x * 4, (size_t)w * 4);
            p->w = w; p->h = h; p->seq++;
            p->rgb = p->fmt.format == SPA_VIDEO_FORMAT_RGBx || p->fmt.format == SPA_VIDEO_FORMAT_RGBA;
            pthread_cond_broadcast(&p->cv);
            pthread_mutex_unlock(&p->mu);
        }
    }
    p_pw_stream_queue_buffer(p->stream, b);
}

static const struct pw_stream_events events = {
    PW_VERSION_STREAM_EVENTS, .state_changed = on_state, .param_changed = on_param, .process = on_process,
};

void zr_pw_close(ZrPw *p) {
    if (!p) return;
    if (p->loop) p_pw_thread_loop_stop(p->loop);
    if (p->stream) p_pw_stream_destroy(p->stream);
    if (p->core) p_pw_core_disconnect(p->core);
    if (p->ctx) p_pw_context_destroy(p->ctx);
    if (p->loop) p_pw_thread_loop_destroy(p->loop);
    free(p->buf); pthread_mutex_destroy(&p->mu); pthread_cond_destroy(&p->cv); free(p);
}

// Takes ownership of fd.
ZrPw *zr_pw_open(int fd, uint32_t node, int fps) {
    if (!load()) return NULL;
    ZrPw *p = calloc(1, sizeof *p);
    pthread_mutex_init(&p->mu, NULL); pthread_cond_init(&p->cv, NULL);
    p->loop = p_pw_thread_loop_new("zigframe", NULL);
    p->ctx = p->loop ? p_pw_context_new(p_pw_thread_loop_get_loop(p->loop), NULL, 0) : NULL;
    if (!p->ctx || p_pw_thread_loop_start(p->loop) < 0) goto fail;
    p_pw_thread_loop_lock(p->loop);
    p->core = p_pw_context_connect_fd(p->ctx, fd, NULL, 0);
    if (p->core) p->stream = p_pw_stream_new(p->core, "zigframe",
        p_pw_properties_new(PW_KEY_MEDIA_TYPE, "Video", PW_KEY_MEDIA_CATEGORY, "Capture", PW_KEY_MEDIA_ROLE, "Screen", NULL));
    int r = -1;
    if (p->stream) {
        p_pw_stream_add_listener(p->stream, &p->hook, &events, p);
        uint8_t b[1024]; struct spa_pod_builder pb = SPA_POD_BUILDER_INIT(b, sizeof b);
        const struct spa_pod *ps[1];
        ps[0] = spa_pod_builder_add_object(&pb, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat,
            SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
            SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw),
            SPA_FORMAT_VIDEO_format, SPA_POD_CHOICE_ENUM_Id(5, SPA_VIDEO_FORMAT_BGRx, SPA_VIDEO_FORMAT_BGRx, SPA_VIDEO_FORMAT_BGRA, SPA_VIDEO_FORMAT_RGBx, SPA_VIDEO_FORMAT_RGBA),
            SPA_FORMAT_VIDEO_size, SPA_POD_CHOICE_RANGE_Rectangle(&SPA_RECTANGLE(1920, 1080), &SPA_RECTANGLE(1, 1), &SPA_RECTANGLE(16384, 16384)),
            SPA_FORMAT_VIDEO_framerate, SPA_POD_CHOICE_RANGE_Fraction(&SPA_FRACTION(fps, 1), &SPA_FRACTION(0, 1), &SPA_FRACTION(1000, 1)));
        r = p_pw_stream_connect(p->stream, PW_DIRECTION_INPUT, node, PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS, ps, 1);
    }
    p_pw_thread_loop_unlock(p->loop);
    if (r >= 0) return p;
fail:
    zr_pw_close(p);
    return NULL;
}

// Waits up to timeout_ms for a new frame. 1 = frame (locked until zr_pw_release), 0 = none, -1 = stream ended.
int zr_pw_acquire(ZrPw *p, int timeout_ms, const uint8_t **data, int *w, int *h, int *rgb) {
    struct timespec ts; clock_gettime(CLOCK_REALTIME, &ts);
    ts.tv_nsec += (timeout_ms % 1000) * 1000000L; ts.tv_sec += timeout_ms / 1000 + ts.tv_nsec / 1000000000L; ts.tv_nsec %= 1000000000L;
    pthread_mutex_lock(&p->mu);
    while (p->seq == p->seen && p->pseq == p->pseen && !p->failed)
        if (pthread_cond_timedwait(&p->cv, &p->mu, &ts)) break;
    if (p->seq != p->seen) { p->seen = p->seq; p->pseen = p->pseq; *data = p->buf; *w = p->w; *h = p->h; *rgb = p->rgb; return 1; }
    p->pseen = p->pseq;
    int f = p->failed;
    pthread_mutex_unlock(&p->mu);
    return f ? -1 : 0;
}
int zr_pw_pointer(ZrPw *p, double *x, double *y, int *text) {
    pthread_mutex_lock(&p->mu);
    *x = p->px; *y = p->py; *text = p->ptr_text;
    int k = p->ptr;
    pthread_mutex_unlock(&p->mu);
    return k;
}
void zr_pw_release(ZrPw *p) { pthread_mutex_unlock(&p->mu); }
