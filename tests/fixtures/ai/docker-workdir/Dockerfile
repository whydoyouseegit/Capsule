FROM python:3.12-alpine
WORKDIR /app
COPY server.py .
WORKDIR /incorrect
USER 1000:1000
EXPOSE 8000
CMD ["python", "server.py"]
