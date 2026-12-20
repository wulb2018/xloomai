/* 读取引擎状态。可选参数修改当前帧率。 */
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include "x_membrane.h"

int main(int argc, char **argv) {
    float fps, bias;
    uint8_t mode;
    if (argc > 1) {
        char *end;
        fps = strtof(argv[1], &end);
        if (end == argv[1] || *end) return 2;
    }
    xm_segment *engine = xm_open("x_portal_engine", argc > 1);
    if (!engine ||
        (argc > 1 && xm_write(engine, 8, &fps, sizeof fps)) ||
        xm_read(engine, 8, &fps, sizeof fps) ||
        xm_read(engine, 4, &mode, sizeof mode) ||
        xm_read(engine, 12, &bias, sizeof bias)) {
        fprintf(stderr, "%s\n", xm_error());
        xm_close(engine);
        return 1;
    }
    printf("fps=%g mode=%u bias=%g\n", fps, (unsigned)mode, bias);
    xm_close(engine);
    return 0;
}
