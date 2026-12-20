const http = require("node:http");
const port = 9011;
http.createServer((_, res) => res.end("Ready")).listen(port, "0.0.0.0");
