export function computeTotal(a: number, b: number): number {
  return add(a, b);
}

export function add(a: number, b: number): number {
  return a + b;
}

export class Greeter {
  constructor(public name: string) {}
  greet(): string {
    return `hello, ${this.name}`;
  }
}

function main(): void {
  console.log(computeTotal(2, 3));
}

main();
