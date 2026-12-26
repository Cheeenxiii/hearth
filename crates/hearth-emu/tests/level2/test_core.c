/*
 * A libretro core for the level 2 scenarios. It draws a fixed picture with
 * the number of frames it has run, plays a 1 kHz tone, and saves its
 * cartridge memory over several frames, so captures and recordings tell
 * exactly what the host did with it.
 *
 * Picture, 240x160 RGB565 (240x280 when the game's content ends with
 * TALL_SUFFIX, so that its lines are less than three screen pixels tall on
 * the 1280x800 output): four quadrants (red top-left, green top-right,
 * blue bottom-left, white bottom-right); a 16x16 marker at (8, 8), green
 * when the cartridge memory held a complete save at the first frame, else
 * black; and along the bottom, 24 cells of 10x8 pixels giving the frame
 * count in binary, least significant bit first, white for 1; and a 16x16
 * marker at (28, 8), yellow when the frontend answered the request for the
 * rumble interface and refused to vibrate a controller that is not there,
 * else black. A pointer that presses draws a 16x16 magenta square around the
 * pixel it points at, for as long as it presses.
 *
 * When the content ends with DOUBLED_SUFFIX, the core changes its video mode
 * at frame DOUBLED_FRAME, as Super NES games do in play: each pixel is sent
 * twice in both directions, and the top-right quadrant turns blue.
 *
 * When the content ends with BLANK_SUFFIX, the picture is white up to frame
 * BLANK_FRAMES, as that of a console that has just been turned on.
 *
 * A game whose content ends with SLOW_SUFFIX takes SLOW_SECONDS to load: long
 * enough for the shell to show its spinner, within the time a launch has.
 *
 * Save: SAVE_SIZE bytes. The body, all but the last STAMP_SIZE bytes, is
 * written as save_byte(i) from frame SAVE_FRAME on, one quarter per frame.
 * From then on the stamp, the last STAMP_SIZE bytes, holds the number of
 * the frame being run, little endian: the memory never settles, as with
 * games that use their battery RAM as work memory, and a committed save
 * tells which frame it was taken after.
 *
 * When the game's content ends with OFF_SUFFIX, the game turns the console off
 * at frame OFF_FRAME, by a request to the frontend.
 *
 * When the content ends with GPU_SUFFIX, the core draws the same picture, tall
 * after TALL_GPU_SUFFIX, with OpenGL ES 3 in the rendering context of the
 * frontend, and tells when it is given the context and when it loses it. After
 * LARGE_GPU_SUFFIX its frame OFF_FRAME is larger than the framebuffer. The option
 * SCALE_OPTION has it draw each pixel as a square of so many. After
 * HEAVY_GPU_SUFFIX the GPU works at each pixel first, for far longer than a frame
 * lasts from the second scale on.
 *
 * When the game's content ends with HANG_SUFFIX, frame HANG_FRAME never ends,
 * as when a crashed game takes its core with it.
 *
 * A game whose content ends with DISCS_SUFFIX has DISCS discs, of which the last
 * cannot be read. The core tells which one it starts with, when the lid opens and
 * on which disc it closes.
 *
 * At frame SAVE_FRAME the core also writes CORE_FILE in the save directory
 * the frontend gives it, as cores that keep their own files do, and
 * UNLOAD_FILE, with the same bytes, as it unloads the game.
 */

#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#define RETRO_API_VERSION 1
#define RETRO_ENVIRONMENT_SHUTDOWN 7
#define RETRO_ENVIRONMENT_SET_PIXEL_FORMAT 10
#define RETRO_ENVIRONMENT_SET_HW_RENDER 14
#define RETRO_ENVIRONMENT_GET_VARIABLE 15
#define RETRO_ENVIRONMENT_SET_VARIABLES 16
#define RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE 17
#define RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE 23
#define RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY 31
#define RETRO_ENVIRONMENT_SET_CONTROLLER_INFO 35
#define RETRO_ENVIRONMENT_SET_GEOMETRY 37
#define RETRO_ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION 57
#define RETRO_ENVIRONMENT_SET_DISK_CONTROL_EXT_INTERFACE 58
#define RETRO_PIXEL_FORMAT_RGB565 2
#define RETRO_HW_CONTEXT_OPENGLES3 4
#define RETRO_HW_FRAME_BUFFER_VALID ((const void *)-1)
#define RETRO_MEMORY_SAVE_RAM 0
#define RETRO_RUMBLE_STRONG 0
#define RETRO_DEVICE_POINTER 6
#define RETRO_DEVICE_ID_POINTER_X 0
#define RETRO_DEVICE_ID_POINTER_Y 1
#define RETRO_DEVICE_ID_POINTER_PRESSED 2

#define WIDTH 240
#define HEIGHT 160
#define TALL_HEIGHT 280
#define TALL_SUFFIX "TALL"
#define DOUBLED_SUFFIX "DOUBLED"
#define DOUBLED_FRAME 120
#define BLANK_SUFFIX "BLANK"
#define BLANK_FRAMES 55
#define OFF_SUFFIX "OFF"
#define OFF_FRAME 150
#define GPU_SUFFIX "GPU"
#define TALL_GPU_SUFFIX "TALL GPU"
#define LARGE_GPU_SUFFIX "LARGE GPU"
#define HEAVY_GPU_SUFFIX "HEAVY GPU"
#define SCALE_OPTION "hearth_test_scale"
#define SLOW_SUFFIX "SLOW"
#define SLOW_SECONDS 8
#define HANG_SUFFIX "HANG"
#define HANG_FRAME 60
#define DISCS_SUFFIX "DISCS"
#define DISCS 3
#define FPS 60.0
#define SAMPLE_RATE 32768.0
#define TONE_HZ 1000.0
#define SAVE_SIZE 8192
#define STAMP_SIZE 4
#define BODY_SIZE (SAVE_SIZE - STAMP_SIZE)
#define SAVE_FRAME 120
#define CORE_FILE "core.sav"
#define UNLOAD_FILE "unload.sav"
#define COUNTER_BITS 24
#define CELL_WIDTH 10
#define CELL_HEIGHT 8
#define POINTER_SIZE 16

struct retro_system_info {
    const char *library_name;
    const char *library_version;
    const char *valid_extensions;
    bool need_fullpath;
    bool block_extract;
};

struct retro_game_geometry {
    unsigned base_width, base_height, max_width, max_height;
    float aspect_ratio;
};

struct retro_system_timing {
    double fps, sample_rate;
};

struct retro_system_av_info {
    struct retro_game_geometry geometry;
    struct retro_system_timing timing;
};

struct retro_game_info {
    const char *path;
    const void *data;
    size_t size;
    const char *meta;
};

struct retro_controller_description {
    const char *desc;
    unsigned id;
};

struct retro_controller_info {
    const struct retro_controller_description *types;
    unsigned num_types;
};

struct retro_rumble_interface {
    bool (*set_rumble_state)(unsigned port, unsigned effect, uint16_t strength);
};

struct retro_disk_control_ext_callback {
    bool (*set_eject_state)(bool ejected);
    bool (*get_eject_state)(void);
    unsigned (*get_image_index)(void);
    bool (*set_image_index)(unsigned index);
    unsigned (*get_num_images)(void);
    bool (*replace_image_index)(unsigned index, const struct retro_game_info *info);
    bool (*add_image_index)(void);
    bool (*set_initial_image)(unsigned index, const char *path);
    bool (*get_image_path)(unsigned index, char *path, size_t len);
    bool (*get_image_label)(unsigned index, char *label, size_t len);
};

struct retro_hw_render_callback {
    unsigned context_type;
    void (*context_reset)(void);
    uintptr_t (*get_current_framebuffer)(void);
    void (*(*get_proc_address)(const char *name))(void);
    bool depth, stencil, bottom_left_origin;
    unsigned version_major, version_minor;
    bool cache_context;
    void (*context_destroy)(void);
    bool debug_context;
};

struct retro_variable {
    const char *key;
    const char *value;
};

#define GL_VERSION 0x1F02
#define GL_SCISSOR_TEST 0x0C11
#define GL_COLOR_BUFFER_BIT 0x4000
#define GL_FRAMEBUFFER 0x8D40
#define GL_TRIANGLES 4
#define GL_FRAGMENT_SHADER 0x8B30
#define GL_VERTEX_SHADER 0x8B31

static const char heavy_vertex_shader[] =
    "#version 300 es\n"
    "void main() {\n"
    "    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));\n"
    "    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);\n"
    "}\n";
static const char heavy_fragment_shader[] =
    "#version 300 es\n"
    "precision highp float;\n"
    "out vec4 color;\n"
    "void main() {\n"
    "    vec2 p = gl_FragCoord.xy / 1000.0;\n"
    "    for (int i = 0; i < 10000; i++) p = fract(p.yx * 1.7 + p * 0.3);\n"
    "    color = vec4(p, 0.0, 1.0);\n"
    "}\n";

typedef bool (*retro_environment_t)(unsigned cmd, void *data);
typedef void (*retro_video_refresh_t)(const void *data, unsigned width, unsigned height,
                                      size_t pitch);
typedef void (*retro_audio_sample_t)(int16_t left, int16_t right);
typedef size_t (*retro_audio_sample_batch_t)(const int16_t *data, size_t frames);
typedef void (*retro_input_poll_t)(void);
typedef int16_t (*retro_input_state_t)(unsigned port, unsigned device, unsigned index,
                                       unsigned id);

static retro_environment_t environment;
static retro_video_refresh_t video_refresh;
static retro_audio_sample_batch_t audio_batch;
static retro_input_poll_t input_poll;
static retro_input_state_t input_state;

static uint16_t picture[WIDTH * TALL_HEIGHT];
static uint16_t doubled_picture[2 * WIDTH * 2 * HEIGHT];
static unsigned height = HEIGHT;
static bool doubles;
static bool starts_blank;
static bool turns_off;
static uint8_t save[SAVE_SIZE];
static int16_t audio[2 * 1024];
static bool hangs;
static bool lid_open;
static unsigned discs;
static unsigned disc;
static uint32_t frames;
static double phase;
static double samples_owed;
static bool loaded_save;
static struct retro_rumble_interface rumble;
static bool rumble_refused;
static char core_file[4096];
static char unload_file[4096];

static bool uses_gpu;
static bool draws_too_large;
static struct retro_hw_render_callback hardware;
static const unsigned char *(*gl_get_string)(unsigned name);
static void (*gl_bind_framebuffer)(unsigned target, unsigned framebuffer);
static void (*gl_enable)(unsigned capability);
static void (*gl_scissor)(int x, int y, int width, int height);
static void (*gl_clear_color)(float red, float green, float blue, float alpha);
static void (*gl_clear)(unsigned mask);
static void (*gl_viewport)(int x, int y, int width, int height);
static unsigned (*gl_create_shader)(unsigned type);
static void (*gl_shader_source)(unsigned shader, int count, const char *const *text,
                                const int *lengths);
static void (*gl_compile_shader)(unsigned shader);
static unsigned (*gl_create_program)(void);
static void (*gl_attach_shader)(unsigned program, unsigned shader);
static void (*gl_link_program)(unsigned program);
static void (*gl_use_program)(unsigned program);
static void (*gl_draw_arrays)(unsigned mode, int first, int count);
static bool is_heavy;
static unsigned scale = 1;

static uint8_t save_byte(size_t i) { return (uint8_t)(i * 7 + 1); }

static bool save_complete(void)
{
    for (size_t i = 0; i < BODY_SIZE; i++)
        if (save[i] != save_byte(i))
            return false;
    return true;
}

static void write_body(const char *path)
{
    FILE *file = fopen(path, "wb");
    if (file) {
        fwrite(save, 1, BODY_SIZE, file);
        fclose(file);
    }
}

static void read_scale(void)
{
    struct retro_variable option = {SCALE_OPTION, NULL};
    if (environment(RETRO_ENVIRONMENT_GET_VARIABLE, &option) && option.value)
        scale = (unsigned)(option.value[0] - '0');
}

static bool set_lid(bool open)
{
    if (!open && disc == DISCS - 1)
        return false;
    lid_open = open;
    if (open)
        fprintf(stderr, "lid open\n");
    else
        fprintf(stderr, "lid closed on disc %u\n", disc + 1);
    return true;
}

static bool is_lid_open(void) { return lid_open; }
static unsigned get_disc(void) { return disc; }
static unsigned count_discs(void) { return discs; }

static bool set_disc(unsigned index)
{
    if (!lid_open)
        return false;
    disc = index;
    return true;
}

static bool set_first_disc(unsigned index, const char *path)
{
    fprintf(stderr, "starts with disc %u: %s\n", index + 1, strrchr(path, '/') + 1);
    disc = index;
    return true;
}

static void attach(unsigned program, unsigned type, const char *text)
{
    unsigned shader = gl_create_shader(type);
    gl_shader_source(shader, 1, &text, NULL);
    gl_compile_shader(shader);
    gl_attach_shader(program, shader);
}

static void build_heavy_program(void)
{
    gl_viewport = (void *)hardware.get_proc_address("glViewport");
    gl_create_shader = (void *)hardware.get_proc_address("glCreateShader");
    gl_shader_source = (void *)hardware.get_proc_address("glShaderSource");
    gl_compile_shader = (void *)hardware.get_proc_address("glCompileShader");
    gl_create_program = (void *)hardware.get_proc_address("glCreateProgram");
    gl_attach_shader = (void *)hardware.get_proc_address("glAttachShader");
    gl_link_program = (void *)hardware.get_proc_address("glLinkProgram");
    gl_use_program = (void *)hardware.get_proc_address("glUseProgram");
    gl_draw_arrays = (void *)hardware.get_proc_address("glDrawArrays");
    unsigned program = gl_create_program();
    attach(program, GL_VERTEX_SHADER, heavy_vertex_shader);
    attach(program, GL_FRAGMENT_SHADER, heavy_fragment_shader);
    gl_link_program(program);
    gl_use_program(program);
}

static void context_reset(void)
{
    gl_get_string = (void *)hardware.get_proc_address("glGetString");
    gl_bind_framebuffer = (void *)hardware.get_proc_address("glBindFramebuffer");
    gl_enable = (void *)hardware.get_proc_address("glEnable");
    gl_scissor = (void *)hardware.get_proc_address("glScissor");
    gl_clear_color = (void *)hardware.get_proc_address("glClearColor");
    gl_clear = (void *)hardware.get_proc_address("glClear");
    if (is_heavy)
        build_heavy_program();
    fprintf(stderr, "context given: %s\n", (const char *)gl_get_string(GL_VERSION));
}

static void context_destroy(void)
{
    fprintf(stderr, "context lost: %s\n", (const char *)gl_get_string(GL_VERSION));
}

static void fill(unsigned x, unsigned y, unsigned w, unsigned h, uint16_t color)
{
    if (uses_gpu) {
        gl_scissor((int)(scale * x), (int)(scale * (height - y - h)), (int)(scale * w),
                   (int)(scale * h));
        gl_clear_color((color >> 11) / 31.0f, (color >> 5 & 63) / 63.0f, (color & 31) / 31.0f, 1);
        gl_clear(GL_COLOR_BUFFER_BIT);
        return;
    }
    for (unsigned row = y; row < y + h; row++)
        for (unsigned col = x; col < x + w; col++)
            picture[row * WIDTH + col] = color;
}

static bool ends_with(const struct retro_game_info *game, const char *suffix)
{
    size_t length = strlen(suffix);
    return game->size >= length &&
           memcmp((const char *)game->data + game->size - length, suffix, length) == 0;
}

static struct retro_game_geometry geometry(unsigned drawn)
{
    unsigned most = doubles ? 2 : scale;
    return (struct retro_game_geometry){
        .base_width = drawn * WIDTH,
        .base_height = drawn * height,
        .max_width = most * WIDTH,
        .max_height = doubles ? most * HEIGHT : most * TALL_HEIGHT,
        .aspect_ratio = 1.5f,
    };
}

static bool is_doubled(void) { return doubles && frames >= DOUBLED_FRAME; }

static void send_picture(void)
{
    if (uses_gpu) {
        unsigned drawn = draws_too_large && frames == OFF_FRAME ? 2 : scale;
        video_refresh(RETRO_HW_FRAME_BUFFER_VALID, drawn * WIDTH, drawn * height, 0);
        return;
    }
    if (!is_doubled()) {
        video_refresh(picture, WIDTH, height, WIDTH * sizeof(uint16_t));
        return;
    }
    if (frames == DOUBLED_FRAME) {
        struct retro_game_geometry doubled = geometry(2);
        environment(RETRO_ENVIRONMENT_SET_GEOMETRY, &doubled);
    }
    for (unsigned y = 0; y < 2 * HEIGHT; y++)
        for (unsigned x = 0; x < 2 * WIDTH; x++)
            doubled_picture[y * 2 * WIDTH + x] = picture[y / 2 * WIDTH + x / 2];
    video_refresh(doubled_picture, 2 * WIDTH, 2 * HEIGHT, 2 * WIDTH * sizeof(uint16_t));
}

void retro_set_environment(retro_environment_t cb)
{
    static const struct retro_variable options[] = {{SCALE_OPTION, "Scale; 1|2|3"}, {0}};
    static const struct retro_controller_description port_1[] = {{"Controller", 1}};
    static const struct retro_controller_description port_2[] = {{"Controller", 1}, {"Multitap", 513}};
    static const struct retro_controller_info ports[] = {{port_1, 1}, {port_2, 2}, {NULL, 0}};
    environment = cb;
    environment(RETRO_ENVIRONMENT_SET_VARIABLES, (void *)options);
    environment(RETRO_ENVIRONMENT_SET_CONTROLLER_INFO, (void *)ports);
}
void retro_set_video_refresh(retro_video_refresh_t cb) { video_refresh = cb; }
void retro_set_audio_sample(retro_audio_sample_t cb) { (void)cb; }
void retro_set_audio_sample_batch(retro_audio_sample_batch_t cb) { audio_batch = cb; }
void retro_set_input_poll(retro_input_poll_t cb) { input_poll = cb; }
void retro_set_input_state(retro_input_state_t cb) { input_state = cb; }
void retro_set_controller_port_device(unsigned port, unsigned device)
{
    fprintf(stderr, "port %u has device %u\n", port + 1, device);
}

unsigned retro_api_version(void) { return RETRO_API_VERSION; }
void retro_init(void)
{
    struct retro_disk_control_ext_callback drive = {
        .set_eject_state = set_lid,
        .get_eject_state = is_lid_open,
        .get_image_index = get_disc,
        .set_image_index = set_disc,
        .get_num_images = count_discs,
        .set_initial_image = set_first_disc,
    };
    unsigned version = 0;
    if (environment(RETRO_ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION, &version) && version >= 1)
        environment(RETRO_ENVIRONMENT_SET_DISK_CONTROL_EXT_INTERFACE, &drive);
}
void retro_deinit(void) {}

void retro_get_system_info(struct retro_system_info *info)
{
    memset(info, 0, sizeof(*info));
    info->library_name = "Hearth test core";
    info->library_version = "1";
    info->valid_extensions = "test";
}

void retro_get_system_av_info(struct retro_system_av_info *info)
{
    info->geometry = geometry(scale);
    info->timing = (struct retro_system_timing){FPS, SAMPLE_RATE};
}

bool retro_load_game(const struct retro_game_info *game)
{
    static const char magic[] = "HEARTH-TEST";
    unsigned format = RETRO_PIXEL_FORMAT_RGB565;
    if (!game || !game->data || game->size < sizeof(magic) - 1 ||
        memcmp(game->data, magic, sizeof(magic) - 1) != 0)
        return false;
    const char *save_directory = NULL;
    if (ends_with(game, SLOW_SUFFIX))
        sleep(SLOW_SECONDS);
    if (ends_with(game, TALL_SUFFIX) || ends_with(game, TALL_GPU_SUFFIX))
        height = TALL_HEIGHT;
    doubles = ends_with(game, DOUBLED_SUFFIX);
    starts_blank = ends_with(game, BLANK_SUFFIX);
    turns_off = ends_with(game, OFF_SUFFIX);
    hangs = ends_with(game, HANG_SUFFIX);
    if (ends_with(game, DISCS_SUFFIX)) {
        discs = DISCS;
        if (disc == DISCS - 1) {
            disc = 0;
            return false;
        }
    }
    uses_gpu = ends_with(game, GPU_SUFFIX);
    draws_too_large = ends_with(game, LARGE_GPU_SUFFIX);
    if (uses_gpu) {
        read_scale();
        is_heavy = ends_with(game, HEAVY_GPU_SUFFIX);
        hardware = (struct retro_hw_render_callback){
            .context_type = RETRO_HW_CONTEXT_OPENGLES3,
            .context_reset = context_reset,
            .bottom_left_origin = true,
            .version_major = 3,
            .context_destroy = context_destroy,
        };
        if (!environment(RETRO_ENVIRONMENT_SET_HW_RENDER, &hardware))
            return false;
    }
    if (!environment(RETRO_ENVIRONMENT_SET_PIXEL_FORMAT, &format))
        return false;
    if (!environment(RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY, &save_directory) || !save_directory)
        return false;
    if (!environment(RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE, &rumble))
        rumble.set_rumble_state = NULL;
    snprintf(core_file, sizeof(core_file), "%s/%s", save_directory, CORE_FILE);
    snprintf(unload_file, sizeof(unload_file), "%s/%s", save_directory, UNLOAD_FILE);
    return true;
}

static void draw_quadrants(void)
{
    fill(0, 0, WIDTH / 2, height / 2, 0xF800);
    fill(WIDTH / 2, 0, WIDTH / 2, height / 2, is_doubled() ? 0x001F : 0x07E0);
    fill(0, height / 2, WIDTH / 2, height / 2, 0x001F);
    fill(WIDTH / 2, height / 2, WIDTH / 2, height / 2, 0xFFFF);
}

/* The first pixel, along an axis of `length` pixels, of the square around the
 * one a pointer coordinate, from -0x7fff to 0x7fff, is on; the square is kept
 * within the picture. */
static unsigned pointed(unsigned id, unsigned length)
{
    int position = input_state(0, RETRO_DEVICE_POINTER, 0, id) + 0x7fff;
    unsigned pixel = (unsigned)position * length / 0xfffe;
    unsigned half = POINTER_SIZE / 2;
    return pixel < half ? 0 : pixel > length - half ? length - POINTER_SIZE : pixel - half;
}

static void draw_pointer(void)
{
    if (input_state(0, RETRO_DEVICE_POINTER, 0, RETRO_DEVICE_ID_POINTER_PRESSED))
        fill(pointed(RETRO_DEVICE_ID_POINTER_X, WIDTH),
             pointed(RETRO_DEVICE_ID_POINTER_Y, height), POINTER_SIZE, POINTER_SIZE, 0xF81F);
}

void retro_unload_game(void)
{
    fprintf(stderr, "game unloaded\n");
    write_body(unload_file);
}

void retro_run(void)
{
    input_poll();
    bool changed = false;
    if (environment(RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE, &changed) && changed)
        read_scale();
    while (hangs && frames == HANG_FRAME)
        pause();
    if (frames == 0) {
        loaded_save = save_complete();
        rumble_refused = rumble.set_rumble_state &&
                         !rumble.set_rumble_state(0, RETRO_RUMBLE_STRONG, 0xFFFF);
    }
    if (uses_gpu) {
        gl_bind_framebuffer(GL_FRAMEBUFFER, (unsigned)hardware.get_current_framebuffer());
        gl_enable(GL_SCISSOR_TEST);
        if (is_heavy) {
            gl_viewport(0, 0, (int)(scale * WIDTH), (int)(scale * height));
            gl_scissor(0, 0, (int)(scale * WIDTH), (int)(scale * height));
            gl_draw_arrays(GL_TRIANGLES, 0, 3);
        }
    }
    draw_quadrants();
    draw_pointer();
    fill(8, 8, 16, 16, loaded_save ? 0x07E0 : 0x0000);
    fill(28, 8, 16, 16, rumble_refused ? 0xFFE0 : 0x0000);

    if (frames >= SAVE_FRAME && frames < SAVE_FRAME + 4) {
        size_t quarter = BODY_SIZE / 4, start = (frames - SAVE_FRAME) * quarter;
        for (size_t i = start; i < start + quarter; i++)
            save[i] = save_byte(i);
    }
    if (frames >= SAVE_FRAME)
        for (size_t i = 0; i < STAMP_SIZE; i++)
            save[BODY_SIZE + i] = (uint8_t)(frames >> (8 * i));
    if (frames == SAVE_FRAME)
        write_body(core_file);

    for (unsigned bit = 0; bit < COUNTER_BITS; bit++)
        fill(bit * CELL_WIDTH, height - CELL_HEIGHT, CELL_WIDTH, CELL_HEIGHT,
             (frames >> bit) & 1 ? 0xFFFF : 0x0000);
    if (starts_blank && frames < BLANK_FRAMES)
        fill(0, 0, WIDTH, height, 0xFFFF);
    send_picture();

    samples_owed += SAMPLE_RATE / FPS;
    size_t count = (size_t)samples_owed;
    samples_owed -= (double)count;
    for (size_t i = 0; i < count; i++) {
        int16_t value = (int16_t)(8192.0 * sin(phase));
        audio[2 * i] = value;
        audio[2 * i + 1] = value;
        phase = fmod(phase + 2.0 * M_PI * TONE_HZ / SAMPLE_RATE, 2.0 * M_PI);
    }
    audio_batch(audio, count);
    if (turns_off && frames == OFF_FRAME)
        environment(RETRO_ENVIRONMENT_SHUTDOWN, NULL);
    frames++;
}

void *retro_get_memory_data(unsigned id) { return id == RETRO_MEMORY_SAVE_RAM ? save : NULL; }
size_t retro_get_memory_size(unsigned id) { return id == RETRO_MEMORY_SAVE_RAM ? SAVE_SIZE : 0; }

void retro_reset(void) { frames = 0; }
size_t retro_serialize_size(void) { return 0; }
bool retro_serialize(void *data, size_t size) { (void)data; (void)size; return false; }
bool retro_unserialize(const void *data, size_t size) { (void)data; (void)size; return false; }
void retro_cheat_reset(void) {}
void retro_cheat_set(unsigned index, bool enabled, const char *code)
{
    (void)index; (void)enabled; (void)code;
}
bool retro_load_game_special(unsigned type, const struct retro_game_info *info, size_t num)
{
    (void)type; (void)info; (void)num;
    return false;
}
unsigned retro_get_region(void) { return 0; }
