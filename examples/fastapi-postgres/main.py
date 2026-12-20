import os
import psycopg
from fastapi import FastAPI

app = FastAPI()


@app.get("/")
def home():
    with psycopg.connect(os.environ["DATABASE_URL"]) as db:
        name, user = db.execute("SELECT current_database(), current_user").fetchone()
        return {"database": name, "role": user}
