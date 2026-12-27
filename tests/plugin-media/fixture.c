// Static test plugin. No connection, microphone, screen or audio device is used.
#include <errno.h>
#include <fcntl.h>
#include <sys/socket.h>
#include <unistd.h>

int main(void) {
    const int families[] = {AF_INET, AF_INET6, AF_UNIX};
    for (unsigned i = 0; i < 3; ++i) {
        if (socket(families[i], SOCK_STREAM, 0) != -1 || errno != EPERM) return 10 + i;
    }
    if (open("private", O_RDONLY) != -1 || errno != EACCES) return 20;
    if (open("new", O_CREAT | O_WRONLY, 0600) != -1 || errno != EACCES) return 21;
    unsigned char buffer[4096];
    for (;;) {
        ssize_t n = read(0, buffer, sizeof buffer);
        if (n == 0) return 0;
        if (n < 0 || write(1, buffer, n) != n) return 30;
    }
}
