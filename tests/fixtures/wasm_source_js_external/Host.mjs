globalThis.hostAdd = (left, right) => left + right;
globalThis.hostGreet = (name) => "hello " + name;
globalThis.hostMap = (value, transform) => transform(value) + 1;
globalThis.hostDescribe = (flag, name, render) => render(flag, name.toUpperCase());
