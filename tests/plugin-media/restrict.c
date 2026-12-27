// Linux feasibility probe only. Run with the static fixture in a private directory.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/landlock.h>
#include <seccomp.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <unistd.h>

static void check(int result, const char *operation) {
    if (result < 0) {
        perror(operation);
        _exit(125);
    }
}

int main(void) {
    check(close_range(3, ~0U, 0), "close inherited descriptors");
    check(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), "no_new_privs");
    int abi = syscall(SYS_landlock_create_ruleset, NULL, 0, LANDLOCK_CREATE_RULESET_VERSION);
    check(abi, "landlock ABI");
    fprintf(stderr, "Landlock ABI %d\n", abi);
    if (abi < 3) return 125;
    // All filesystem rights through ABI 3, including REFER and TRUNCATE.
    struct landlock_ruleset_attr rules = {
        .handled_access_fs = (LANDLOCK_ACCESS_FS_TRUNCATE << 1) - 1,
    };
    int set = syscall(SYS_landlock_create_ruleset, &rules, sizeof rules, 0);
    check(set, "create ruleset");
    struct landlock_path_beneath_attr entry = {
        .allowed_access = LANDLOCK_ACCESS_FS_EXECUTE | LANDLOCK_ACCESS_FS_READ_FILE,
        .parent_fd = open("./fixture", O_PATH | O_CLOEXEC | O_NOFOLLOW),
    };
    check(entry.parent_fd, "open fixture");
    check(syscall(SYS_landlock_add_rule, set, LANDLOCK_RULE_PATH_BENEATH, &entry, 0), "allow fixture");
    check(syscall(SYS_landlock_restrict_self, set, 0), "restrict");
    close(entry.parent_fd);
    close(set);

    // Only allow the static fixture's startup, file probes and pipe I/O.
    // No socket operations, io_uring, new processes or alternative syscall ABI.
    scmp_filter_ctx filter = seccomp_init(SCMP_ACT_ERRNO(EPERM));
    if (!filter) return 125;
    const int allowed[] = {
        SCMP_SYS(read), SCMP_SYS(write), SCMP_SYS(close), SCMP_SYS(openat),
        SCMP_SYS(execve), SCMP_SYS(exit), SCMP_SYS(exit_group), SCMP_SYS(brk),
        SCMP_SYS(arch_prctl), SCMP_SYS(set_tid_address), SCMP_SYS(set_robust_list),
        SCMP_SYS(rseq), SCMP_SYS(prlimit64), SCMP_SYS(getrandom), SCMP_SYS(mprotect),
        SCMP_SYS(readlink), SCMP_SYS(fstat), SCMP_SYS(newfstatat),
    };
    for (size_t i = 0; i < sizeof allowed / sizeof *allowed; ++i) {
        if (seccomp_rule_add(filter, SCMP_ACT_ALLOW, allowed[i], 0)) return 125;
    }
    if (seccomp_load(filter)) return 125;
    execle("./fixture", "fixture", NULL, (char *[]){NULL});
    return 125;
}
