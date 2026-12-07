#include <vips/vips.h>
#include <pthread.h>

static pthread_once_t g_vips_once = PTHREAD_ONCE_INIT;
static int g_vips_ok = 0;

static void init_vips_once(void) {
    if (VIPS_INIT("omarchy-gallery") == 0) {
        vips_cache_set_max(0);
        vips_concurrency_set(1);
        g_vips_ok = 1;
    }
}

int omarchy_vips_webp_thumb(const char *src_path, const char *dst_tmp_path, int width, int height, int quality) {
    pthread_once(&g_vips_once, init_vips_once);
    if (!g_vips_ok) {
        return -1;
    }

    VipsImage *out = NULL;
    int rc = vips_thumbnail(
        src_path,
        &out,
        width,
        "height", height,
        "size", VIPS_SIZE_DOWN,
        "crop", VIPS_INTERESTING_CENTRE,
        NULL
    );
    if (rc != 0 || out == NULL) {
        vips_error_clear();
        if (out != NULL) {
            g_object_unref(out);
        }
        return -2;
    }

    rc = vips_webpsave(
        out,
        dst_tmp_path,
        "Q", quality,
        "strip", TRUE,
        NULL
    );
    g_object_unref(out);
    if (rc != 0) {
        vips_error_clear();
        return -3;
    }
    return 0;
}
