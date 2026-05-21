def compute_total(a, b):
    return add(a, b)


def add(a, b):
    return a + b


class Greeter:
    def __init__(self, name):
        self.name = name

    def greet(self):
        return f"hello, {self.name}"


def main():
    print(compute_total(2, 3))


if __name__ == "__main__":
    main()
