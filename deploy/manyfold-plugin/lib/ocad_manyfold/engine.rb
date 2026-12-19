module OcadManyfold
  class Engine < ::Rails::Engine
    isolate_namespace OcadManyfold

    config.autoload_paths << root.join("app/lib")
    config.eager_load_paths << root.join("app/lib")
  end
end
