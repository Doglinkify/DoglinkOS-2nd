#ifndef DLOS_GL_H
#define DLOS_GL_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define GL_TRIANGLES 0x0004u
#define GL_COLOR_BUFFER_BIT 0x4000u
#define GL_RGBA 0x1908u
#define GL_UNSIGNED_BYTE 0x1401u
#define GL_NO_ERROR 0u
#define GL_INVALID_ENUM 0x0500u
#define GL_INVALID_VALUE 0x0501u
#define GL_INVALID_OPERATION 0x0502u
#define GL_OUT_OF_MEMORY 0x0505u

int32_t dlos_gl_create_context(int32_t width, int32_t height);
void dlos_gl_destroy_context(void);

void glClearColor(float r, float g, float b, float a);
void glClear(uint32_t mask);
void glViewport(int32_t x, int32_t y, int32_t width, int32_t height);
void glBegin(uint32_t mode);
void glEnd(void);
void glColor3f(float r, float g, float b);
void glColor4f(float r, float g, float b, float a);
void glVertex2f(float x, float y);
void glVertex3f(float x, float y, float z);
void glReadPixels(int32_t x, int32_t y, int32_t width, int32_t height,
                  uint32_t format, uint32_t type, void *pixels);
uint32_t glGetError(void);

#ifdef __cplusplus
}
#endif

#endif
