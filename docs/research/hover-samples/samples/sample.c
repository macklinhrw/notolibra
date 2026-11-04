#include <stdio.h>
#include <string.h>

/**
 * @brief Adds two numbers.
 *
 * Longer description with `code` and a list:
 * - one
 * - two
 *
 * @param a The first number.
 * @param[in] b The second number.
 * @return The sum.
 * @note Overflow is undefined.
 * @deprecated Use add64.
 */
int add(int a, int b) { return a + b; }

int main(void) {
    printf("%d\n", add(1, 2));
    return (int)strlen("x");
}
