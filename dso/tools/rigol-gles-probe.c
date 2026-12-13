// Native DevHub smoke test. Render and verify a full HD GLES frame offscreen.
#include <EGL/egl.h>
#include <GLES3/gl31.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static GLuint shader(GLenum type, const char *source) {
    GLuint result = glCreateShader(type);
    glShaderSource(result, 1, &source, NULL);
    glCompileShader(result);
    GLint compiled = 0;
    glGetShaderiv(result, GL_COMPILE_STATUS, &compiled);
    if (!compiled) {
        char message[512];
        glGetShaderInfoLog(result, sizeof message, NULL, message);
        fprintf(stderr, "%s\n", message);
        exit(1);
    }
    return result;
}

static double seconds(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec * 1e-9;
}

int main(void) {
    const EGLint width = 1920, height = 1080;
    EGLDisplay d = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    EGLint count = 0;
    EGLConfig cfg;
    const EGLint config[] = {EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT,
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8,
        EGL_BLUE_SIZE, 8, EGL_NONE};
    const EGLint dimensions[] = {EGL_WIDTH, width, EGL_HEIGHT, height, EGL_NONE};
    const EGLint version[] = {EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 1, EGL_NONE};
    if (!eglInitialize(d, NULL, NULL) || !eglBindAPI(EGL_OPENGL_ES_API) ||
        !eglChooseConfig(d, config, &cfg, 1, &count) || count != 1) return 1;
    EGLSurface surface = eglCreatePbufferSurface(d, cfg, dimensions);
    EGLContext ctx = eglCreateContext(d, cfg, EGL_NO_CONTEXT, version);
    if (!eglMakeCurrent(d, surface, surface, ctx)) return 1;

    const char *renderer = (const char *)glGetString(GL_RENDERER);
    printf("%s | %s\n", renderer, (const char *)glGetString(GL_VERSION));
    if (!strstr(renderer, "Mali-T860")) return 1;
    GLuint program = glCreateProgram();
    glAttachShader(program, shader(GL_VERTEX_SHADER,
        "#version 310 es\nvoid main(){vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2);"
        "gl_Position=vec4(2.*p-1.,0.,1.);}"));
    glAttachShader(program, shader(GL_FRAGMENT_SHADER,
        "#version 310 es\nprecision highp float; out vec4 color; uniform float phase;"
        "void main(){color=vec4(gl_FragCoord.x/1920.,gl_FragCoord.y/1080.,phase,1.);}"));
    glLinkProgram(program);
    GLint linked = 0;
    glGetProgramiv(program, GL_LINK_STATUS, &linked);
    if (!linked) return 1;
    glUseProgram(program);
    glViewport(0, 0, width, height);
    GLint phase = glGetUniformLocation(program, "phase");
    glDrawArrays(GL_TRIANGLES, 0, 3);
    glFinish();
    const int frames = 30;
    double start = seconds();
    for (int i = 0; i < frames; ++i) {
        glUniform1f(phase, i % 2);
        glDrawArrays(GL_TRIANGLES, 0, 3);
        glFinish();
    }
    double elapsed = seconds() - start;
    unsigned char rgba[4];
    glReadPixels(width / 2, height / 4, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, rgba);
    printf("1920x1080, %d completed GPU draws, %.2f ms/draw, readback %u %u %u %u\n",
        frames, 1000. * elapsed / frames, rgba[0], rgba[1], rgba[2], rgba[3]);
    int ok = glGetError() == GL_NO_ERROR && abs((int)rgba[0]-128) <= 2 &&
        abs((int)rgba[1]-64) <= 2 && rgba[2] == 255;
    eglMakeCurrent(d, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroyContext(d, ctx);
    eglDestroySurface(d, surface);
    eglTerminate(d);
    return ok ? 0 : 1;
}
