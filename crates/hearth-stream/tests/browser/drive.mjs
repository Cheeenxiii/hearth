// Opens the page in Chromium. Each line that comes is an expression to evaluate there, or
// "leave", and each has a line for an answer, in JSON.
import { createRequire } from "node:module";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
const { chromium } = createRequire("/")("playwright");

const browser = await chromium.launch({ args: ["--autoplay-policy=no-user-gesture-required"] });
const page = await browser.newPage();
page.on("console", (message) => console.error("page:", message.text()));
page.on("pageerror", (error) => console.error("page:", error));
await page.goto(pathToFileURL(process.argv[2]).href);
console.log(JSON.stringify(browser.version()));
for await (const line of createInterface({ input: process.stdin })) {
  if (line === "leave") {
    await page.goto("about:blank");
    console.log("null");
  } else {
    console.log(JSON.stringify(await page.evaluate(line) ?? null));
  }
}
await browser.close();
