FROM node:24-slim

WORKDIR /app

COPY package*.json ./
RUN npm ci --omit=dev

COPY tsconfig.json ./
COPY src ./src

# Build TypeScript using a lightweight stage or dev tool
RUN npm install --no-save typescript && npx tsc -p tsconfig.json && npm uninstall --no-save typescript

ENV NODE_ENV=production
ENV PORT=4780
ENV HOST=0.0.0.0
ENV WATTPULSE_DATA_DIR=/data

VOLUME ["/data"]
EXPOSE 4780

CMD ["node", "dist/index.js"]
