PREFIX ?= /usr/local
PORTAL ?= 1
SERVICE = org.freedesktop.impl.portal.desktop.knavefiles.service

.PHONY: build install uninstall
build:
	cargo build --release --locked
install: build
	install -Dm755 target/release/knave-files $(DESTDIR)$(PREFIX)/bin/knave-files
	install -Dm644 data/knave-files.desktop $(DESTDIR)$(PREFIX)/share/applications/knave-files.desktop
	install -Dm644 data/icons/knave-files.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/knave-files.svg
ifeq ($(PORTAL),1)
	sed 's|/usr/local/bin/knave-files|$(PREFIX)/bin/knave-files|' data/$(SERVICE) \
		| install -Dm644 /dev/stdin $(DESTDIR)$(PREFIX)/share/dbus-1/services/$(SERVICE)
	install -Dm644 data/knavefiles.portal $(DESTDIR)$(PREFIX)/share/xdg-desktop-portal/portals/knavefiles.portal
else ifeq ($(PORTAL),0)
	rm -f $(DESTDIR)$(PREFIX)/share/dbus-1/services/$(SERVICE)
	rm -f $(DESTDIR)$(PREFIX)/share/xdg-desktop-portal/portals/knavefiles.portal
else
	$(error PORTAL must be 1 or 0)
endif
uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/knave-files
	rm -f $(DESTDIR)$(PREFIX)/share/applications/knave-files.desktop
	rm -f $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/knave-files.svg
	rm -f $(DESTDIR)$(PREFIX)/share/dbus-1/services/$(SERVICE)
	rm -f $(DESTDIR)$(PREFIX)/share/xdg-desktop-portal/portals/knavefiles.portal
