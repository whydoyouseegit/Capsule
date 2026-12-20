import os
from urllib.parse import urlparse
import pymysql
from flask import Flask

app = Flask(__name__)


@app.get("/")
def home():
    url = urlparse(os.environ["MYSQL_URL"])
    with pymysql.connect(host=url.hostname, port=url.port, user=url.username,
                         password=url.password, database=url.path[1:]) as db:
        with db.cursor() as cur:
            cur.execute("SELECT DATABASE(), CURRENT_USER()")
            name, user = cur.fetchone()
            return {"database": name, "role": user}
