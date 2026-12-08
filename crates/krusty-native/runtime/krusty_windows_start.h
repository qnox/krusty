#ifndef KRUSTY_WINDOWS_START_H
#define KRUSTY_WINDOWS_START_H

/* The MSVC ABI emits a reference to this marker when an object uses floating-point code. */
int _fltused;

/* The PE entry has no argc/argv contract. Windows supplies its command line and process
   environment as UTF-16. Keep one UTF-8 snapshot of each for the life of the program. */
__declspec(dllimport) const uint16_t *GetCommandLineW(void);
__declspec(dllimport) uint16_t **CommandLineToArgvW(const uint16_t *command_line, int32_t *argc);
__declspec(dllimport) void *LocalFree(void *memory);
__declspec(dllimport) uint16_t *GetEnvironmentStringsW(void);
__declspec(dllimport) int32_t FreeEnvironmentStringsW(uint16_t *environment);
__declspec(dllimport) int32_t WideCharToMultiByte(uint32_t code_page, uint32_t flags,
                                                 const uint16_t *source, int32_t units,
                                                 char *output, int32_t bytes,
                                                 const char *default_character,
                                                 int32_t *used_default_character);

static inline int32_t kt_utf8_process_text(const uint16_t *source, int32_t units, char *out,
                                          int32_t capacity) {
    int32_t bytes = WideCharToMultiByte(65001 /* CP_UTF8 */, 0, source, units, out, capacity,
                                        NULL, NULL);
    if (bytes <= 0)
        KT_SYS_FAIL("krusty: could not decode process text\n");
    return bytes;
}

static char **kt_windows_arguments(uint16_t **wide, int32_t count) {
    int32_t bytes = 0;
    for (int32_t index = 0; index < count; index++) {
        int32_t size = kt_utf8_process_text(wide[index], -1, NULL, 0);
        if (size > INT32_MAX - bytes)
            kt_fail_oom();
        bytes += size;
    }
    char **argv = kt_map(((size_t)count + 1) * sizeof(char *) + (size_t)bytes);
    char *text = (char *)(argv + count + 1);
    for (int32_t index = 0; index < count; index++) {
        argv[index] = text;
        int32_t size = kt_utf8_process_text(wide[index], -1, text, bytes);
        text += size;
        bytes -= size;
    }
    return argv;
}

static char **kt_windows_environment(const uint16_t *wide) {
    const uint16_t *end = wide;
    size_t count = 0;
    while (*end != 0) {
        do {
            end++;
        } while (*end != 0);
        end++;
        count++;
    }
    size_t units = (size_t)(end - wide) + 1;
    if (units > INT32_MAX)
        kt_fail_oom();
    int32_t bytes = kt_utf8_process_text(wide, (int32_t)units, NULL, 0);
    char **envp = kt_map((count + 1) * sizeof(char *) + (size_t)bytes);
    char *text = (char *)(envp + count + 1);
    kt_utf8_process_text(wide, (int32_t)units, text, bytes);
    for (size_t index = 0; index < count; index++) {
        envp[index] = text;
        while (*text++ != '\0') {}
    }
    return envp;
}

__attribute__((noreturn)) void kt_process_start(void) {
    int32_t argc;
    uint16_t **wide_argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    if (wide_argv == NULL)
        KT_SYS_FAIL("krusty: could not read process arguments\n");
    char **argv = kt_windows_arguments(wide_argv, argc);
    LocalFree(wide_argv);

    uint16_t *wide_envp = GetEnvironmentStringsW();
    if (wide_envp == NULL)
        KT_SYS_FAIL("krusty: could not read process environment\n");
    char **envp = kt_windows_environment(wide_envp);
    FreeEnvironmentStringsW(wide_envp);
    kt_run_program(argc, argv, envp);
}

#endif /* KRUSTY_WINDOWS_START_H */
