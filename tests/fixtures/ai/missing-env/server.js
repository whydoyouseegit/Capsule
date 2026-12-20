const http = require("node:http");
const message = process.env.APP_MESSAGE;
if (!message) throw new Error("Missing required APP_MESSAGE");
http.createServer((_, res) => res.end(message)).listen(3000, "0.0.0.0");
