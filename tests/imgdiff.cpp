// imgdiff A.png B.png DIFF.png: fails if the images differ by more than GPU rounding.
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <vector>

#define STB_IMAGE_IMPLEMENTATION
#define STB_IMAGE_WRITE_IMPLEMENTATION
#include "stb_image.h"
#include "stb_image_write.h"

int main(int argc, char** argv) {
  if (argc != 4) return 2;
  int w, h, w2, h2, n;
  const unsigned char* a = stbi_load(argv[1], &w, &h, &n, 4);
  const unsigned char* b = stbi_load(argv[2], &w2, &h2, &n, 4);
  if (!a || !b) { std::printf("cannot read %s\n", a ? argv[2] : argv[1]); return 1; }
  if (w != w2 || h != h2) { std::printf("size %dx%d, expected %dx%d\n", w, h, w2, h2); return 1; }
  std::vector<unsigned char> diff(size_t(w) * size_t(h) * 4, 255);
  int worst = 0;
  size_t off = 0;
  for (size_t i = 0; i < diff.size(); i += 4) {
    int d = 0;
    for (size_t c = 0; c < 4; c++) d = std::max(d, std::abs(a[i + c] - b[i + c]));
    worst = std::max(worst, d);
    if (d > 3) off++;
    diff[i + 1] = diff[i + 2] = static_cast<unsigned char>(255 - std::min(255, d * 8));
  }
  std::printf("%zu pixels differ, worst by %d of 255\n", off, worst);
  // Edges may round differently between GPUs; anything visible may not.
  if (worst <= 24 && off <= diff.size() / 4 / 1000) return 0;
  stbi_write_png(argv[3], w, h, 4, diff.data(), w * 4);
  std::printf("see %s\n", argv[3]);
  return 1;
}
