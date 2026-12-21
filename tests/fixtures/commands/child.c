// Repository-owned process lifecycle fixture. No command interpretation.
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int argc, char **argv) {
    alarm(8);
    if (argc != 3 || strcmp(argv[1], "-Pk")) return 2;
    const char *mode = argv[0];
    char cwd[64];
    if (!getcwd(cwd, sizeof cwd) || strcmp(cwd, "/") ||
        strcmp(getenv("PATH"), "/usr/bin:/bin") || strcmp(getenv("LC_ALL"), "C") ||
        strcmp(getenv("LANG"), "C") || getenv("HOME") || getenv("UG_TEST_SECRET") ||
        getchar() != EOF || getpgrp() != getpid()) return 3;
    const char *fd = getenv("UG_PROBE_FD");
    if (!fd || fcntl(atoi(fd), F_GETFD) != -1 || errno != EBADF) return 7;
    fprintf(stderr, "private diagnostic\n");
    if (!strcmp(mode, "overflow")) {
        char block[4096];
        memset(block, 'x', sizeof block);
        block[sizeof block - 1] = '\n';
        for (int i = 0; i < 65; ++i) fwrite(block, 1, sizeof block, stdout);
        return 0;
    }
    if (!strcmp(mode, "no-eof")) {
        pid_t pid = fork();
        if (pid < 0) return 4;
        if (!pid) { alarm(8); pause(); _exit(5); }
    }
    printf("Filesystem 1024-blocks Used Available Capacity Mounted on\n");
    printf("fixture 100 45 55 45%% %s\n", argv[2]);
    fflush(stdout);
    if (!strcmp(mode, "hang")) pause();
    if (!strcmp(mode, "closed")) { close(1); pause(); }
    return !strcmp(mode, "fail") ? 6 : 0;
}
