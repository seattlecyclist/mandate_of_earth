# The static landing page (web/site). Built from the repo root by Kamal.
FROM nginxinc/nginx-unprivileged:1.27-alpine
COPY deploy/kamal/site/default.conf /etc/nginx/conf.d/default.conf
COPY --chown=root:root web/site /usr/share/nginx/html
USER root
RUN rm -rf /usr/share/nginx/html/tools /usr/share/nginx/html/README.md
USER 101
EXPOSE 8080
