FROM python:3.12-alpine
WORKDIR /app
COPY . .
USER 1000
EXPOSE 8000
CMD ["python", "-m", "http.server", "8000"]
