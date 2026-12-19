Gem::Specification.new do |spec|
  spec.name = "ocad_manyfold"
  spec.version = "0.1.0"
  spec.authors = ["OCAD"]
  spec.summary = "OCAD file format, conversion, and web editor plugin for Manyfold"
  spec.license = "MIT"
  spec.files = Dir["app/**/*", "lib/**/*", "config/**/*", "README.md"]
  spec.metadata = { "manyfold_version" => ">= 0.146" }
  spec.require_paths = ["lib"]
  spec.required_ruby_version = ">= 3.2"
end
