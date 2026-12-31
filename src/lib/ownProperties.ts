/** Define an enumerable data property, including for keys such as `__proto__`. */
export function setOwn(record: object, key: string, value: unknown): void {
  Object.defineProperty(record, key, {
    value,
    enumerable: true,
    configurable: true,
    writable: true,
  });
}

/** Merge string-keyed records without invoking inherited setters. */
export function assignOwn(target: object, source: object): void {
  for (const [key, value] of Object.entries(source)) setOwn(target, key, value);
}
