// Development adapter for RichDEM's unperturbed D8 depression fill.
#include <iostream>
#include <richdem/depressions/depressions.hpp>

int main() {
    int width, height;
    if (!(std::cin >> width >> height) || width < 3 || height < 3) return 1;
    richdem::Array2D<int> dem(width, height);
    for (int y = 0; y < height; ++y)
        for (int x = 0; x < width; ++x)
            if (!(std::cin >> dem(x,y))) return 1;
    richdem::FillDepressions<richdem::Topology::D8>(dem);
    for (int y = 0; y < height; ++y)
        for (int x = 0; x < width; ++x)
            std::cout << dem(x,y) << ' ';
}
