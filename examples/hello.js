console.log(`Hello from edon ${Edon.version}`);

const source = await Edon.readTextFile(new URL(import.meta.url));
console.log("This script has", source.split("\n").length - 1, "lines");

setTimeout(() => console.log("...and an event loop"), 100);
