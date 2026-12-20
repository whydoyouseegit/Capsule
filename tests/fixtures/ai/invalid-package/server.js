const http = require("node:http");
http.createServer((_, res) => res.end("Ready")).listen(3000, "0.0.0.0");
