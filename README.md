# detoc

A tool for packing/unpacking UE5 IoStore containers (.utoc + .ucas files). It supports:

* Extracting assets from IoStore containers into legacy format (.uasset + .uexp), e.g. for editing with
  [UAssetGUI](https://github.com/atenfyr/UAssetGUI).

* Packing legacy assets into IoStore containers.

## Acknowledgements

detoc is a fork and rewrite of [retoc](https://github.com/trumank/retoc). If it proves helpful to you,
please direct your appreciation to the authors of retoc (trumank and Archengius), as they did all the hard work!
If you run into a bug in detoc, please report it on the [detoc issue tracker](https://github.com/hypermodule/detoc/issues).

## GUI usage

### Unpacking

![unpacking](docs/unpack.png)

### Packing

![packing](docs/pack.png)

## CLI usage

Run `detoc --help` to see the available commands and options. The two common workflows are:

### Unpacking

```console
detoc unpack <PAKS_PATH> --version <VER> [--output <OUTPUT_PATH>] [--filter <SUBSTRING>]  
```

(The `--output` and `--filter` options are optional.)

**Example:**

```shell
detoc unpack "/home/hyper/Games/Solarpunk/Solarpunk/Content/Paks/" --version UE5_7 --output "/home/hyper/Modding/ExtractedGameFiles/" --filter BP_Hourglass
```

Run `detoc unpack --help` to see more options.

### Packing

```console
detoc pack <MODFILES_PATH> --version <VER> [--output <OUTPUT_PATH>]
```

(The `--output` option is optional.)

**Example:**

```shell
detoc pack "/home/hyper/Modding/ExtractedGameFiles/" --version UE5_7 --output "/home/hyper/Modding/MyMod_P.utoc"
```

Run `detoc pack --help` to see more options.

## Contributing

All contributions are welcome, including LLM-assisted ones. However, please respect the following rules:

* While it's fine to get help from an LLM for code contributions, all PR descriptions and issue descriptions
  must be written by you in your own human words.

* Support for UE4 is out of scope for detoc. Feel free to create your own fork if you want to work on that.

* For the detoc and detoc_cli crates, stick to the "house style" already used in those crates
  (inspired by Epic's [coding standard](https://dev.epicgames.com/documentation/unreal-engine/epic-cplusplus-coding-standard-for-unreal-engine)
  and using a maximum line length of 125 characters).

## License

detoc and detoc_cli are licensed under the [MIT License](LICENSE.txt), while detoc_gui is licensed under MIT and
[EPL-2.0](crates/detoc_gui/assets/icons/LICENSE-EPL-2.0.txt) (it includes Eclipse Platform icons under EPL-2.0; see
[NOTICE.txt](crates/detoc_gui/assets/icons/NOTICE.txt)).
