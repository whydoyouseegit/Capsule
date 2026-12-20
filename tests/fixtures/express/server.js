const express = require("express");
const app = express();
app.get("/", (_, response) => response.send("Capsule HTTP check"));
app.listen(process.env.PORT || 3000, "0.0.0.0");
