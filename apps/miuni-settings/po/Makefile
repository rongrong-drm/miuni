DOMAIN = miuni-settings
POT = $(DOMAIN).pot
SOURCES = $(addprefix ../,$(shell grep '\.rs$$' POTFILES))
UI = $(wildcard ../resources/ui-prebuilt/*.ui)

$(POT): POTFILES $(SOURCES) $(UI) ../resources/ui/*.blp
	xgettext --from-code=UTF-8 --language=Rust --keyword=gettext \
		--add-comments=TRANSLATORS --package-name=$(DOMAIN) \
		--package-version=0.1.0 --msgid-bugs-address=https://github.com/miuni/miuni/issues \
		-o $(POT) $(SOURCES)
	xgettext --join-existing --from-code=UTF-8 --language=Glade \
		--add-comments=TRANSLATORS --package-name=$(DOMAIN) \
		--package-version=0.1.0 --msgid-bugs-address=https://github.com/miuni/miuni/issues \
		-o $(POT) $(UI)

.PHONY: pot clean
pot: $(POT)
clean:
	rm -f $(POT)
