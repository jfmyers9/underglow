// Deliberately no HID or vendor SDK linkage: captures the real engine's frames.
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

typedef struct {
    bool connected; const char *model; uint8_t rows, columns, led_max;
    int type; bool v2; int layout; bool small, multi;
} RgbInfo;
static RgbInfo info = {true, "Wooting 80HE", 6, 17, 117, 5, true, 0, false, true};
static void record(const char *message) {
    FILE *f = fopen(getenv("UNDERGLOW_TEST_RGB_LOG"), "a");
    if (f) { fprintf(f, "%s\n", message); fclose(f); }
}
__attribute__((constructor)) static void loaded(void) { record("load"); }
bool wooting_rgb_kbd_connected(void) { record("open"); return true; }
bool wooting_rgb_close(void) { record("close"); return true; }
bool wooting_rgb_direct_set_key(uint8_t r, uint8_t c, uint8_t red, uint8_t green, uint8_t blue) { return true; }
bool wooting_rgb_direct_set_lightbar_colors(const uint8_t *colors) {
    char line[65] = "bar ";
    for (int i = 0; i < 30; ++i) snprintf(line + 4 + 2 * i, 3, "%02x", colors[i]);
    record(line);
    return true;
}
bool wooting_rgb_direct_reset_lightbar(void) { record("bar reset"); return true; }
bool wooting_rgb_array_update_keyboard(void) { return true; }
void wooting_rgb_array_auto_update(bool enabled) {}
bool wooting_rgb_array_set_full(const uint8_t *colors) {
    FILE *f = fopen(getenv("UNDERGLOW_TEST_RGB_LOG"), "a");
    if (!f) return false;
#ifdef FRAME_TIMING
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    fprintf(f, "tick %lld%09ld\n", (long long)now.tv_sec, now.tv_nsec);
#else
    fputs("frame ", f);
    for (unsigned int i = 0; i < 6 * 21 * 3; ++i) fprintf(f, "%02x", colors[i]);
    fputc('\n', f);
#endif
    fclose(f);
    return true;
}
RgbInfo *wooting_rgb_device_info(void) { return &info; }
int wooting_rgb_device_layout(void) { return 0; }
