/* Read a 1px instrumentation marker without screenshotting whole windows. */
#define _POSIX_C_SOURCE 200809L
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static double epoch_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME,&t);
    return t.tv_sec * 1000.0 + t.tv_nsec / 1000000.0;
}

static unsigned component(unsigned long pixel,unsigned long mask) {
    if (!mask) return 0;
    while (!(mask&1)) { mask >>= 1; pixel >>= 1; }
    return (unsigned)(255*(pixel&mask)/mask);
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    Display *d=XOpenDisplay(NULL);
    if (!d) return 3;
    Window w=(Window) strtoul(argv[1],NULL,0);
    int prev=-1;
    while (1) {
        double start=epoch_ms();
        XImage *x=XGetImage(d,w,8,8,1,1,AllPlanes,ZPixmap);
        double end=epoch_ms();
        if (!x) return 4;
        unsigned long pixel=XGetPixel(x,0,0);
        unsigned r=component(pixel,x->red_mask),g=component(pixel,x->green_mask),b=component(pixel,x->blue_mask);
        XDestroyImage(x);
        int green=r<100 && g>=155 && g>r+70 && g>b+40 && b>65;
        if (prev!=green) {
            printf("{\"green\":%s,\"epoch_ms\":%.3f,\"read_start_ms\":%.3f,\"rgb\":[%u,%u,%u]}\n",
                   green?"true":"false",end,start,r,g,b);
            fflush(stdout);
            prev=green;
        }
        struct timespec delay={0,5000000};
        nanosleep(&delay,NULL);
    }
}
