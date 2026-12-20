from flask import Flask
import humanize

app = Flask(__name__)

@app.get("/")
def index():
    return humanize.intcomma(1000)
