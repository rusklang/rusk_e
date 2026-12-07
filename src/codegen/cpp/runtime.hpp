// Rusk-provided code: MIT-0
#include <bit>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <limits>
#include <memory>
#include <new>
#include <stdexcept>
#include <string>
#include <tuple>
#include <utility>
#include <vector>

namespace rusk_detail {
using i64 = std::int64_t;
using u64 = std::uint64_t;
using byte = std::uint8_t;
using str = std::string;

constexpr auto min_int = std::numeric_limits<i64>::min();
constexpr auto max_int = std::numeric_limits<i64>::max();

constexpr i64 from_bits(u64 bits) { return std::bit_cast<i64>(bits); }
constexpr u64 bits(i64 n) { return static_cast<u64>(n); }
constexpr i64 add(i64 a, i64 b) { return from_bits(bits(a) + bits(b)); }
constexpr i64 sub(i64 a, i64 b) { return from_bits(bits(a) - bits(b)); }
// The LIR checks the divisor and shift count before reaching these operations.
inline i64 signed_div(i64 a, i64 b) { return a / b; }
inline i64 signed_rem(i64 a, i64 b) { return a % b; }
inline i64 shift_left(i64 a, i64 count) { return from_bits(bits(a) << count); }
inline i64 shift_right(i64 a, i64 count) { return a >> count; }

constexpr u64 magnitude(i64 n) { return n < 0 ? u64{0} - bits(n) : bits(n); }

inline std::tuple<i64, bool> checked_add(i64 a, i64 b) {
    return {add(a, b), (b > 0 && a > max_int - b) || (b < 0 && a < min_int - b)};
}
inline std::tuple<i64, bool> checked_sub(i64 a, i64 b) {
    return {sub(a, b), (b > 0 && a < min_int + b) || (b < 0 && a > max_int + b)};
}
inline std::tuple<i64, bool> checked_mul(i64 a, i64 b) {
    const u64 limit = bits(max_int) + ((a < 0) != (b < 0));
    const u64 divisor = magnitude(b);
    return {from_bits(bits(a) * bits(b)), divisor != 0 && magnitude(a) > limit / divisor};
}

#ifdef __SIZEOF_INT128__
using i128 = __int128_t;
using u128 = __uint128_t;

constexpr i128 from_bits(u128 bits) { return std::bit_cast<i128>(bits); }
constexpr u128 bits(i128 n) { return static_cast<u128>(n); }
constexpr i128 add(i128 a, i128 b) { return from_bits(bits(a) + bits(b)); }
constexpr i128 sub(i128 a, i128 b) { return from_bits(bits(a) - bits(b)); }
inline i128 signed_div(i128 a, i128 b) { return a / b; }
inline i128 signed_rem(i128 a, i128 b) { return a % b; }
inline i128 shift_left(i128 a, i128 count) { return from_bits(bits(a) << count); }
inline i128 shift_right(i128 a, i128 count) { return a >> count; }

inline std::tuple<i128, bool> checked_add(i128 a, i128 b) {
    i128 result;
    bool overflow = __builtin_add_overflow(a, b, &result);
    return {result, overflow};
}
inline std::tuple<i128, bool> checked_sub(i128 a, i128 b) {
    i128 result;
    bool overflow = __builtin_sub_overflow(a, b, &result);
    return {result, overflow};
}
inline std::tuple<i128, bool> checked_mul(i128 a, i128 b) {
    i128 result;
    bool overflow = __builtin_mul_overflow(a, b, &result);
    return {result, overflow};
}
#endif

constexpr auto max_element_bytes = std::numeric_limits<std::ptrdiff_t>::max() - 16;

template <typename Sequence>
bool allocate(Sequence& target, i64 length) {
    using Element = typename Sequence::value_type;
    if (length < 0 || bits(length) > static_cast<u64>(max_element_bytes) / sizeof(Element)) {
        return true;
    }
    try {
        target.assign(static_cast<std::size_t>(length), Element{});
        return false;
    } catch (const std::bad_alloc&) {
        return true;
    } catch (const std::length_error&) {
        return true;
    }
}

template <typename Sequence>
bool append(Sequence& target, typename Sequence::value_type value) {
    if (target.size() >= static_cast<u64>(max_element_bytes) / sizeof(typename Sequence::value_type)) {
        return true;
    }
    try {
        target.push_back(value);
        return false;
    } catch (const std::bad_alloc&) {
        return true;
    } catch (const std::length_error&) {
        return true;
    }
}

inline bool space(int ch) { return ch == 32 || (ch >= 9 && ch <= 13); }

// Token reads leave their terminating whitespace for a subsequent line read.
inline int pending_byte = EOF;
inline int take_byte() {
    if (pending_byte != EOF) return std::exchange(pending_byte, EOF);
    return std::getchar();
}

inline int first_byte() {
    int ch;
    do {
        ch = take_byte();
    } while (space(ch));
    return ch;
}

inline std::tuple<i64, i64> read_int() {
    int ch = first_byte();
    if (ch == EOF) {
        return {0, 1};
    }
    const bool negative = ch == '-';
    if (negative || ch == '+') {
        ch = std::getchar();
    }
    const u64 limit = bits(max_int) + negative;
    u64 value = 0;
    do {
        if (ch < '0' || ch > '9') {
            return {0, 2};
        }
        const auto digit = static_cast<u64>(ch - '0');
        if (value > (limit - digit) / 10) {
            return {0, 3};
        }
        value = value * 10 + digit;
        ch = std::getchar();
    } while (ch != EOF && !space(ch));
    pending_byte = ch;
    return {from_bits(negative ? u64{0} - value : value), 0};
}

inline std::tuple<str, i64> read_str(bool line) {
    int ch = line ? take_byte() : first_byte();
    if (ch == EOF) return {str{}, 1};
    str value;
    while (ch != EOF && !(line ? ch == '\n' : space(ch))) {
        if (ch > 127) return {str{}, 2};
        if (append(value, static_cast<char>(ch))) return {str{}, 3};
        ch = std::getchar();
    }
    if (!line) pending_byte = ch;
    if (line && !value.empty() && value.back() == '\r') value.pop_back();
    return {std::move(value), 0};
}

struct runtime_failure {};

[[noreturn]] inline void fail(const char* location, const char* message) {
    std::fflush(nullptr);
    std::fputs(location, stderr);
    std::fputs(message, stderr);
    std::fputc('\n', stderr);
    throw runtime_failure{};
}
