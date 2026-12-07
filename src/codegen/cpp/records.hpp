
template<class T>
struct record_box {
    std::unique_ptr<T> value;
    record_box() = default;
    explicit record_box(T item) : value(std::make_unique<T>(std::move(item))) {}
    record_box(record_box const& other)
        : value(other.value ? std::make_unique<T>(*other.value) : nullptr) {}
    record_box(record_box&&) noexcept = default;
    record_box& operator=(record_box other) noexcept {
        value.swap(other.value);
        return *this;
    }
    bool operator==(record_box const& other) const {
        if (!value || !other.value) return !value && !other.value;
        return *value == *other.value;
    }
};

template<class T>
struct immutable_record_box {
    std::shared_ptr<const T> value;
    immutable_record_box() = default;
    explicit immutable_record_box(T item) : value(std::make_shared<const T>(std::move(item))) {}
    bool operator==(immutable_record_box const& other) const {
        return value == other.value || (value && other.value && *value == *other.value);
    }
};
