from fastapi import FastAPI

app = FastAPI()


@app.get("/")
def index():
    return {"message": "Capsule HTTP check"}
